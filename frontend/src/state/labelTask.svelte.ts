// 標記指示檔：一個檔裝好幾首，每首只標指定的幾段。放進來後在譜面清單最上面自成一列。
// 每一首當成「不在清單裡的紀錄」開啟（records.svelte.ts 的 GuestRecords），標注流程和一般譜面相同，
// 差別是只能標指定的步驟（annotation 的 scope），而且只讀譜不求解，標記者看不到模型的手。
// 進度存在本機的 maimotion-tasks 資料庫；匯出是一般的整包標記檔，檔案格式見 lib/labelTask.ts。

import { untrack } from 'svelte';
import type { AnnotationDraft } from '../lib/annotation';
import { chartNoteKeys, isDesktop } from '../lib/api';
import { STORE_TASKS, STORE_TASK_DRAFTS, dbDelete, dbDeleteKeys, dbGetAll, dbPut, hashText } from '../lib/db';
import { spotFrom } from '../lib/doubt';
import {
  countItem,
  isDone,
  itemName,
  nextUnfinished,
  parseTask,
  splitTaskStep,
  sumCounts,
  type LabelTask,
  type TaskCount,
  type TaskItem,
} from '../lib/labelTask';
import { annotation, isStepDone, type Step } from './annotation.svelte';
import { saveExport, showSaved } from './exportPrefs.svelte';
import { playback } from './playback.svelte';
import { records, type ChartRecord, type GuestRecords, type TimelineMarker } from './records.svelte';
import { exportRecords } from './recordsIO.svelte';
import { session } from './session.svelte';
import { toasts } from './toasts.svelte';

const TOAST = 'label-task';
/** 播放一段時前後多留的秒數：前面留多一點，才看得到手是怎麼接過來的。 */
const LEAD = 2;
const TAIL = 0.7;

interface StoredTask extends LabelTask {
  addedAt: number;
  /** 上次開著的那一首（sha256） */
  last?: string;
}

/** 一首標到哪裡；id 是這首的紀錄 id（guestId）。 */
interface TaskDraft {
  id: string;
  taskId: string;
  annotation?: AnnotationDraft;
  markers?: TimelineMarker[];
}

/** 目前這首要標的一段。 */
interface TaskSection {
  from: number;
  to: number;
  steps: Step[];
  done: boolean;
}

/** 用原譜的雜湊認曲目，指示檔換過順序、補過曲目，標過的進度照樣接得上。 */
function guestId(taskId: string, item: TaskItem): string {
  return `task:${taskId}:${item.sha256}`;
}

/** 這一首不能用的原因；沒問題回傳 null。 */
async function problemOf(item: TaskItem): Promise<string | null> {
  if ((await hashText(item.source)) !== item.sha256) return '附的原譜被改過。';
  if (!isDesktop()) return null;
  try {
    const keys = new Set(await chartNoteKeys(item.source));
    const known = item.sections.flat().every((step) => keys.has(splitTaskStep(step)?.key ?? ''));
    return known ? null : '要標的地方和譜面對不起來，請先更新 MaiMotionDemo。';
  } catch (error) {
    return String(error);
  }
}

class LabelTasks implements GuestRecords {
  /** 放進來的指示檔，新的在前。 */
  tasks = $state.raw<readonly StoredTask[]>([]);
  #drafts = $state.raw<Readonly<Record<string, TaskDraft>>>({});
  #ready: Promise<void>;
  /** 打開時就已經標完的曲目：回頭修改時不自動跳去下一首。 */
  #reviewing = false;
  /** 「播放這一段」設的循環片段。 */
  #loop: { from: number; to: number } | null = null;

  constructor() {
    records.guest = this;
    annotation.onScopeDone = (auto) => this.#songDone(auto);
    this.#ready = this.#load();
  }

  async #load(): Promise<void> {
    const [tasks, drafts] = await Promise.all([
      dbGetAll<StoredTask>(STORE_TASKS),
      dbGetAll<TaskDraft>(STORE_TASK_DRAFTS),
    ]);
    this.#drafts = Object.fromEntries((drafts ?? []).map((draft) => [draft.id, draft]));
    this.tasks = (tasks ?? []).sort((a, b) => b.addedAt - a.addedAt);
  }

  // ---- 不在清單裡的紀錄 ----

  #byId = $derived(
    new Map(
      this.tasks.flatMap((task) =>
        task.items.map((item, index) => [guestId(task.id, item), { task, index, item }] as const),
      ),
    ),
  );

  get(id: string): ChartRecord | null {
    const at = this.#byId.get(id);
    if (!at) return null;
    const { annotation, markers } = this.#drafts[id] ?? {};
    return {
      id,
      createdAt: at.task.addedAt,
      name: itemName(at.item),
      source: at.item.source,
      sourceHash: at.item.sha256,
      sections: at.item.sections,
      annotation,
      markers,
    };
  }

  save(id: string, changes: Pick<ChartRecord, 'annotation' | 'markers'>): void {
    const at = this.#byId.get(id);
    if (!at) return;
    const draft = $state.snapshot({ ...this.#drafts[id], ...changes, id, taskId: at.task.id }) as TaskDraft;
    this.#drafts = { ...this.#drafts, [id]: draft };
    void dbPut(STORE_TASK_DRAFTS, draft);
  }

  // ---- 進度 ----

  /** 目前開著的是哪份指示檔的哪一首；開著一般譜面時是 null。 */
  current = $derived(this.#byId.get(records.activeId ?? '') ?? null);

  #counts = $derived(
    new Map(
      this.tasks.map((task) => [
        task.id,
        task.items.map((item) => {
          const id = guestId(task.id, item);
          // 正在標的那首看還沒存檔的草稿，進度馬上跟著變。
          const draft = annotation.recordId === id ? annotation.draft : this.#drafts[id]?.annotation;
          return countItem(item, draft?.notes);
        }),
      ]),
    ),
  );

  /** 每一首標完了幾段，順序和指示檔裡的曲目相同。 */
  counts(taskId: string): readonly TaskCount[] {
    return this.#counts.get(taskId) ?? [];
  }

  total(taskId: string): TaskCount {
    return sumCounts(this.counts(taskId));
  }

  /** 目前這首要標的每一段，依時間排。 */
  sections = $derived.by<TaskSection[]>(() => {
    if (!annotation.scope) return [];
    const found = new Map<number, Step[]>();
    for (const step of annotation.steps) {
      const section = annotation.sectionOf(step);
      if (section !== null) found.set(section, [...(found.get(section) ?? []), step]);
    }
    return [...found.values()].map((steps) => ({
      from: steps[0].time,
      to: steps[steps.length - 1].time,
      steps,
      done: steps.every((step) => isStepDone(step, annotation.stepMark(step))),
    }));
  });

  /** 目前這一步在第幾段（從 0 起）；選到不用標的 Note 時是 -1。 */
  at = $derived.by(() => {
    const key = annotation.currentStep?.key;
    return this.sections.findIndex((section) => section.steps.some((step) => step.key === key));
  });

  // ---- 開啟與前進 ----

  /** 放進標記指示檔並打開最後一份（同一份再放一次就接著標）；errors 是不能用的檔案與曲目。 */
  async add(files: readonly { name: string; text: string }[]): Promise<{ added: number; errors: string[] }> {
    await this.#ready;
    const errors: string[] = [];
    let added = 0;
    let latest: string | null = null;
    for (const file of files) {
      const parsed = parseTask(file.text);
      if (!parsed.ok) {
        errors.push(`${file.name}：${parsed.error}`);
        continue;
      }
      const { id, title } = parsed.task;
      const problems = await Promise.all(parsed.task.items.map(problemOf));
      const items = parsed.task.items.filter((_, index) => problems[index] === null);
      errors.push(
        ...parsed.errors,
        ...parsed.task.items.flatMap((item, index) => (problems[index] ? [`${item.title}：${problems[index]}`] : [])),
      );
      if (items.length === 0) continue;
      if (this.current?.task.id === id) this.#close();
      const before = this.tasks.find((task) => task.id === id);
      const task: StoredTask = { addedAt: Date.now(), ...before, id, title, items };
      this.tasks = [task, ...this.tasks.filter((other) => other.id !== id)];
      void dbPut(STORE_TASKS, task);
      added += 1;
      latest = id;
    }
    if (latest) void this.open(latest);
    return { added, errors };
  }

  /** 打開指示檔的一首（預設是上次那首），選到第一個還沒標的地方。 */
  async open(taskId: string, index?: number): Promise<void> {
    const task = this.tasks.find((other) => other.id === taskId);
    if (!task) return;
    const at = index ?? Math.max(0, task.items.findIndex((item) => item.sha256 === task.last));
    const item = task.items[at];
    const looping = this.#isLooping();
    const playing = playback.playing;
    try {
      if (!(await session.loadChart(item.source))) return;
    } catch (error) {
      toasts.show({
        id: TOAST,
        tone: 'error',
        title: `無法開啟「${item.title}」`,
        body: error instanceof Error ? error.message : String(error),
        keepBody: true,
      });
      return;
    }
    // 讀譜的時候可能剛好被移除。
    if (!this.tasks.some((other) => other.id === taskId)) return;
    records.activeId = guestId(taskId, item);
    annotation.bind(records.active);
    this.tasks = this.tasks.map((other) => (other.id === taskId ? { ...other, last: item.sha256 } : other));
    void dbPut(STORE_TASKS, this.tasks.find((other) => other.id === taskId));
    this.#reviewing = isDone(this.counts(taskId)[at]);
    annotation.selectFirst();
    if (looping) this.#reloop(playing);
  }

  /** 選到一段裡第一個還沒標的步驟；都標了就選第一步。 */
  #select(section: TaskSection | null | undefined): void {
    const steps = section?.steps;
    const target = steps?.find((step) => !isStepDone(step, annotation.stepMark(step))) ?? steps?.[0];
    if (target) annotation.selectStep(target);
  }

  /** 前一段或後一段。 */
  move(direction: 1 | -1): void {
    this.#select(spotFrom(this.sections, this.sections[this.at]?.from ?? playback.time, direction));
  }

  /** 點時間軸上的一段；slack 是容許的誤差（秒）。 */
  pick(time: number, slack: number): void {
    this.#select(this.sections.find(({ from, to }) => time >= from - slack && time <= to + slack));
  }

  /** 指定的步驟都標完了（annotation.onScopeDone）：開下一首還沒標完的；全部標完就說一聲，留在原地。 */
  #songDone(auto: boolean): boolean {
    const at = this.current;
    if (!at || (auto && this.#reviewing)) return false;
    const { task, index, item } = at;
    const next = nextUnfinished(this.counts(task.id), index);
    if (next !== null) {
      toasts.show({
        id: TOAST,
        tone: 'ok',
        title: `「${item.title}」標完了，接著標「${task.items[next].title}」`,
        action: { label: '回上一首', icon: 'rotate-ccw', run: () => void this.open(task.id, index) },
      });
      void this.open(task.id, next);
      return true;
    }
    this.#reviewing = true;
    toasts.show({
      id: TOAST,
      tone: 'ok',
      title: `「${task.title}」全部標完了`,
      sticky: true,
      action: { label: '匯出標記檔', icon: 'download', run: () => void this.export(task.id) },
    });
    return true;
  }

  // ---- 播放一段 ----

  /** 從頭循環播放目前這一段；之後跳到別段或下一首，循環也跟著過去（見 followLoop）。 */
  playSection(): void {
    this.#reloop(true);
  }

  /** 循環片段換成目前這一段；play 是要不要從頭播放，不播就停在原地。 */
  #reloop(play: boolean): void {
    const section = this.sections[this.at];
    if (!section) return;
    const { start, end } = session.bounds;
    // 有 Slide 要標滑行的手時，播到滑完為止。
    const last = Math.max(section.to, ...section.steps.map(({ note, part }) => (part === 'track' ? note.endSeconds : 0)));
    playback.setLoopStart(Math.max(start, section.from - LEAD));
    playback.setLoopEnd(Math.min(end, last + TAIL));
    playback.setLoop(true);
    this.#loop = { from: playback.loopStart, to: playback.loopEnd };
    if (!play) return;
    playback.seek(playback.loopStart);
    playback.play();
  }

  /** 循環的還是「播放這一段」設的那段；使用者自己改過片段或關掉循環就不是。 */
  #isLooping(): boolean {
    return (
      playback.loopEnabled && playback.loopStart === this.#loop?.from && playback.loopEnd === this.#loop?.to
    );
  }

  /** 掛在 $effect 裡：循環播放一段時跳到別段，就換成循環那一段。 */
  followLoop(): void {
    void this.at;
    untrack(() => {
      if (this.#isLooping()) this.#reloop(playback.playing);
    });
  }

  // ---- 匯出與移除 ----

  /** 標過的曲目匯出成一個整包標記檔；沒標完也可以先匯出。 */
  async export(taskId: string): Promise<void> {
    const task = this.tasks.find((other) => other.id === taskId);
    if (!task) return;
    annotation.flush();
    const ids = task.items
      .map((item) => guestId(taskId, item))
      .filter((id) => Object.keys(this.#drafts[id]?.annotation?.notes ?? {}).length > 0);
    const left = this.total(taskId);
    try {
      const result = await exportRecords(ids, { id: taskId, title: task.title });
      if (!result) {
        toasts.show({ id: TOAST, tone: 'warn', title: '還沒有標任何地方' });
        return;
      }
      const path = await saveExport(result.text, result.fileName);
      if (path) {
        showSaved(TOAST, '已匯出標記檔', path, isDone(left) ? undefined : `還有 ${left.total - left.done} 段沒標`);
      }
    } catch (error) {
      toasts.show({ id: TOAST, tone: 'error', title: '匯出失敗', body: String(error) });
    }
  }

  /** 移除一份指示檔和標到一半的進度；通知上可以復原。 */
  remove(taskId: string): void {
    const task = this.tasks.find((other) => other.id === taskId);
    if (!task) return;
    if (this.current?.task.id === taskId) {
      this.#close();
      session.clearResult();
    }
    const drafts = Object.values(this.#drafts).filter((draft) => draft.taskId === taskId);
    this.#put(
      this.tasks.filter((other) => other !== task),
      Object.values(this.#drafts).filter((draft) => draft.taskId !== taskId),
    );
    void dbDelete(STORE_TASKS, taskId);
    void dbDeleteKeys(STORE_TASK_DRAFTS, drafts.map((draft) => draft.id));
    toasts.show({
      id: TOAST,
      tone: 'info',
      title: `已移除「${task.title}」`,
      body: '標到一半的內容一起移除；按「復原」可以放回來。',
      action: {
        label: '復原',
        icon: 'rotate-ccw',
        run: () => {
          this.#put([task, ...this.tasks], [...Object.values(this.#drafts), ...drafts]);
          void dbPut(STORE_TASKS, task);
          for (const draft of drafts) void dbPut(STORE_TASK_DRAFTS, draft);
        },
      },
    });
  }

  /** 清除使用者資料後呼叫。 */
  reset(): void {
    this.#put([], []);
  }

  #put(tasks: readonly StoredTask[], drafts: readonly TaskDraft[]): void {
    this.tasks = [...tasks].sort((a, b) => b.addedAt - a.addedAt);
    this.#drafts = Object.fromEntries(drafts.map((draft) => [draft.id, draft]));
  }

  /** 收起目前這首（先把還沒存的標注存好）。 */
  #close(): void {
    records.activeId = null;
    annotation.bind(null);
  }
}

export const labelTask = new LabelTasks();
