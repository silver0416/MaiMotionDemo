<script lang="ts">
  import { bounce } from '../lib/press';
  import { saveExport, showSaved } from '../state/exportPrefs.svelte';
  import { tick } from 'svelte';
  import BranchPanel from './BranchPanel.svelte';
  import Deferred from './Deferred.svelte';
  import Dropdown from './Dropdown.svelte';
  import { segmented } from '../lib/segmented';
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte';
  import Icon from './Icon.svelte';
  import LaneGraph, { laneColumnWidth } from './LaneGraph.svelte';
  import LineChips from './LineChips.svelte';
  import ModelPicker from './ModelPicker.svelte';
  import VirtualList from './VirtualList.svelte';
  import ResizeHandle from './ResizeHandle.svelte';
  import {
    assignLanes,
    CONFIDENCE_LABEL,
    inBranch,
    fileName,
    isPrefilledPart,
    isWifi,
    laneRows,
    MAIN_LINE,
    MAIN_NAME,
    modelMarks as modelMarksOf,
    neededParts,
    parseFile,
    prefilledParts,
    spansByTime,
    stepConfidence,
  } from '../lib/annotation';
  import { scoringOf, type ScoringChoice } from '../lib/contract';
  import CopyDebugButton from './CopyDebugButton.svelte';
  import { appVersion } from '../lib/api';
  import { COMPARE_ALERT_TITLE, buildCompareReport, copyText, versionInfoLines, type CompareSpot } from '../lib/debug';
  import { formatClock } from '../lib/format';
  import { updateState } from '../state/update.svelte';
  import { noteLabel, stepLabel } from '../lib/notes';
  import { skippedPartLabel, skippedSpots } from '../lib/skipped';
  import { annotation, isStepDone, type ListFilter, type Step, type StepPart } from '../state/annotation.svelte';
  import { labelTask } from '../state/labelTask.svelte';
  import { playback } from '../state/playback.svelte';
  import { records } from '../state/records.svelte';
  import { SOLVER_REVISION, session } from '../state/session.svelte';
  import { toasts } from '../state/toasts.svelte';
  import { videoSync } from '../state/videoSync.svelte';
  import {
    addToGroup,
    cancelGroup,
    clearPrefilledGroups,
    confirmAllGroups,
    groupPicked,
    markGroupAt,
    playGroup,
    prefillGroups,
    removeFromGroup,
    removeGroup,
  } from '../state/groups';
  import type { Confidence, Diagnostic, Hand, Note, NoteAnnotation, TrackHand } from '../lib/types';
  import Keys from './Keys.svelte';
  import { keymap } from '../lib/keymap.svelte';
  import type { ShortcutId } from '../lib/shortcuts';

  type View = 'label' | 'branch' | 'memo' | 'share' | 'compare';
  const VIEWS: { id: View; label: string }[] = [
    { id: 'label', label: '逐顆標注' },
    { id: 'branch', label: '打法' },
    { id: 'memo', label: '備註' },
    { id: 'share', label: '分享' },
    { id: 'compare', label: '比對' },
  ];
  const FILTERS: { id: ListFilter; label: string }[] = [
    { id: 'all', label: '全部' },
    { id: 'todo', label: '還沒確認' },
    { id: 'prefilled', label: '預填待確認' },
    { id: 'doubt', label: '模型沒把握' },
    { id: 'diff', label: '與模型不同' },
    { id: 'memo', label: '有備註' },
    { id: 'unsure', label: '不確定／皆可' },
  ];
  /** 要有模型的手才用得到的篩選。 */
  const MODEL_FILTERS: ReadonlySet<ListFilter> = new Set(['prefilled', 'doubt', 'diff']);
  const CONFIDENCES: Confidence[] = ['sure', 'unsure', 'either'];

  let view = $state<View>('label');

  // ---- 標記指示檔的曲目：只標指定的步驟，沒有模型的手，也不分打法與分組，只留逐顆標注。
  const inTask = $derived(annotation.scope !== null);
  const page = $derived<View>(inTask ? 'label' : view);
  const filters = $derived(inTask ? FILTERS.filter(({ id }) => !MODEL_FILTERS.has(id)) : FILTERS);

  // ---- 清單高度：固定高度貼在面板底部，上方內容多寡不會讓清單位置跳動。
  const LIST_KEY = 'maimotion.annotate-list-height.v1';
  const LIST_DEFAULT = 320;
  const LIST_MIN = 160;
  /** 上方編輯區至少留下的高度。 */
  const UPPER_MIN = 160;

  function loadListHeight(): number {
    try {
      const value = Number(localStorage.getItem(LIST_KEY));
      return Number.isFinite(value) && value > 0 ? value : LIST_DEFAULT;
    } catch {
      return LIST_DEFAULT;
    }
  }

  let listHeight = $state(loadListHeight());
  let panelHeight = $state(0);
  let headHeight = $state(0);
  const listMax = $derived(Math.max(LIST_MIN, panelHeight - headHeight - UPPER_MIN));
  const shownList = $derived(Math.round(Math.min(listMax, Math.max(LIST_MIN, listHeight))));

  function setListHeight(value: number): void {
    listHeight = value;
    try {
      localStorage.setItem(LIST_KEY, String(value));
    } catch {
      // 無法保存只影響下次開啟的高度。
    }
  }

  const note = $derived<Note | null>(session.selectedNote);
  const current = $derived<Step | null>(annotation.currentStep);
  /** 這顆要標哪幾步；標記指示檔的曲目選到不用標的 Note 時是空的。信心也是一步一組。 */
  const parts = $derived<StepPart[]>(note ? annotation.partsOf(note) : []);
  const need = $derived({ hand: parts.includes('hand'), track: parts.includes('track') });
  /** Slide 的起點與滑行分兩步標；目前這一步在編輯區會標出來。 */
  const split = $derived(parts.length > 1);
  const mark = $derived<NoteAnnotation | undefined>(annotation.mark(note));
  const noteShape = $derived(note?.pathId ? session.pathById.get(note.pathId)?.shape : undefined);
  const wifi = $derived(note ? isWifi(note, noteShape) : false);
  /** 編輯區的預填提示；有起點的 Slide 只有一步是預填時寫出是哪一步。 */
  const prefillText = $derived.by(() => {
    const parts = prefilledParts(mark);
    if (!parts.hand && !parts.track) return null;
    if (split && parts.hand !== parts.track) return parts.hand ? '起點是模型預填，尚未確認' : '滑行是模型預填，尚未確認';
    return '模型預填，尚未確認';
  });

  /** 模型的手，一律取候選方案（不是盤面上的真人打法），用來比對。 */
  const modelSolution = $derived(session.solutions[session.solutionIndex] ?? session.solutions[0] ?? null);
  const modelMarks = $derived.by(() =>
    modelSolution
      ? modelMarksOf(modelSolution, annotation.ordered)
      : new Map<string, Omit<NoteAnnotation, 'key'>>(),
  );

  const stats = $derived(annotation.stats);
  const percent = $derived(stats.total > 0 ? Math.round((100 * stats.done) / stats.total) : 0);

  /** 這一步和模型不同；human 是這一步自己的標註（annotation.stepMark），這一步是預填時不算。 */
  function stepDiffers(step: Step, human: NoteAnnotation | undefined): boolean {
    if (!human || isPrefilledPart(human, step.part)) return false;
    const model = modelMarks.get(step.note.id);
    if (!model) return false;
    if (step.part === 'hand') return !!human.hand && !!model.hand && human.hand !== model.hand;
    return !!human.track && !!model.track && human.track !== model.track;
  }

  $effect(() => annotation.watchDoubts());

  /** 清單一列一步；信心每一步各自有，備註是整顆的，只列在它的第一步。 */
  const rows = $derived.by(() => {
    const filter = annotation.filter;
    const seen = new Set<string>();
    return annotation.steps.filter((step) => {
      // 分支以步驟為單位，起點與滑行可能分屬不同的線：確認狀態看這一步自己的標註。
      const own = annotation.stepMark(step);
      const human = annotation.mark(step.note);
      const first = !seen.has(step.note.id);
      seen.add(step.note.id);
      switch (filter) {
        case 'todo':
          return !isStepDone(step, own);
        case 'prefilled':
          return isPrefilledPart(own, step.part);
        case 'doubt':
          return annotation.doubtful.has(step.key);
        case 'diff':
          return stepDiffers(step, own);
        case 'memo':
          return first && !!human?.memo;
        case 'unsure': {
          const confidence = stepConfidence(step.note, human, step.part);
          return confidence === 'unsure' || confidence === 'either';
        }
        default:
          return true;
      }
    });
  });

  // ---- 打法分支 ----
  const branches = $derived(annotation.draft.branches);
  const hasBranches = $derived(branches.length > 0);
  const lanes = $derived(assignLanes(branches));
  const laneCount = $derived(Math.max(1, ...lanes.values()) + 1);
  /** 清單每一列的分支圖；範圍以目前看得到的列計算。 */
  const listLanes = $derived(
    hasBranches
      ? laneRows(
          rows.map((step) => step.time),
          spansByTime(
            rows.map((step) => step.time),
            branches,
          ),
          branches,
          lanes,
          rows.map((step) => annotation.lineOfStep(step.note, step.part)),
        )
      : [],
  );
  /** 目前這一步歸哪條線、這一步有哪些打法可選（分支以步驟為單位）。 */
  const stepLine = $derived(current ? annotation.lineOfStep(current.note, current.part) : MAIN_LINE);
  const stepLines = $derived(current ? annotation.linesAt(current) : []);
  /** 起點與滑行分屬不同的線時，說明各自在哪條線。 */
  const splitText = $derived.by(() => {
    if (!note || !split) return null;
    const hand = annotation.lineOfStep(note, 'hand');
    const track = annotation.lineOfStep(note, 'track');
    return hand === track ? null : `起點在${annotation.lineName(hand)}，滑行在${annotation.lineName(track)}`;
  });

  // ---- 右鍵標記新分支：先標起點，再點終點（以步驟為單位，Slide 的起點與滑行可以分開） ----
  const pending = $derived(annotation.pendingStep);
  /** 標記中選到的另一步，當作終點候選。 */
  const endCandidate = $derived(pending && current && current.key !== pending.key ? current : null);

  /** 起點到終點（或只有起點）這段的時間範圍，用來在清單上標出範圍。 */
  function pendingSpan(end: Step | null): { from: number; to: number } {
    if (!pending) return { from: 0, to: -1 };
    const stop = end ? end.time : pending.time;
    return { from: Math.min(pending.time, stop), to: Math.max(pending.time, stop) };
  }

  const pendingRange = $derived(pendingSpan(endCandidate));

  /** 終點候選預設併入目前路線在那一步走的線。 */
  const endInto = $derived(endCandidate ? annotation.lineOfStep(endCandidate.note, endCandidate.part) : MAIN_LINE);

  function finishBranch(end: Step) {
    const branch = annotation.finishMark(end);
    if (branch) branchCreated(branch);
  }

  function branchCreated(branch: { name: string; from: number; to: number; parent: string; merge: string }) {
    toasts.show({
      id: 'branch-create',
      tone: 'ok',
      title: `已建立「${branch.name}」`,
      body: `${annotation.rangeText(branch.from, branch.to)}，從${annotation.lineName(branch.parent)}分出、併入${annotation.lineName(branch.merge)}，已複製目前的手順；現在的路線走這條分支。`,
    });
  }

  function deleteBranch(id: string) {
    const name = annotation.lineName(id);
    const before = annotation.removeBranch(id);
    if (!before) return;
    toasts.show({
      id: 'branch-remove',
      tone: 'ok',
      title: `已刪除「${name}」`,
      body: '按「復原」可以還原。',
      action: { label: '復原', run: () => annotation.restore(before) },
    });
  }

  /** fromBar：從選取工具列的「更多」打開，選單只放批次動作。 */
  let menu = $state<{ stepKey: string; x: number; y: number; fromBar?: boolean } | null>(null);
  const menuStep = $derived(menu ? (annotation.steps.find((step) => step.key === menu?.stepKey) ?? null) : null);
  /** 在選取的列上按右鍵（或從工具列打開）時，選單改成對全部選取的批次動作。 */
  const menuBulk = $derived(
    !!menu && annotation.picking && (!!menu.fromBar || annotation.picked.includes(menu.stepKey)),
  );

  /** 選取涵蓋幾顆音符（Slide 的起點與滑行算同一顆）。 */
  const pickedNotes = $derived(new Set(annotation.pickedSteps.map((step) => step.note.id)).size);

  /**
   * 對選取的步驟一次做的動作；右鍵選單與工具列的「⋯」共用。
   * 分組與分支在工具列上已經有按鈕，從工具列打開時（onRow 為 false）不重複列出。
   */
  function bulkItems(onRow: boolean): MenuItem[] {
    const steps = annotation.pickedSteps;
    const n = steps.length;
    const notes = pickedNotes;
    const items: MenuItem[] = [
      { id: 'pick-L', label: `左手 L（${n} 步）`, icon: 'hand' },
      { id: 'pick-R', label: `右手 R（${n} 步）`, icon: 'hand' },
      ...CONFIDENCES.map(
        (value, index): MenuItem => ({
          id: `pick-conf-${value}`,
          label: `信心：${CONFIDENCE_LABEL[value]}`,
          icon: 'circle-dot',
          divider: index === 0,
        }),
      ),
      ...(inTask ? [] : [{ id: 'pick-confirm', label: '確認預填', icon: 'check', divider: true } satisfies MenuItem]),
      { id: 'pick-clear', label: '清除手', icon: 'eraser', divider: inTask },
    ];
    if (onRow && annotation.groupsAvailable && notes >= 2) {
      items.push({ id: 'pick-group', label: `建立分組（${notes} 顆）`, icon: 'brackets', divider: true });
    }
    if (onRow && n > 0 && records.activeId && !inTask) {
      items.push({
        id: 'pick-branch',
        label: `建立分支（${annotation.rangeText(steps[0].time, steps[n - 1].time)}）`,
        icon: 'git-branch',
        divider: !(annotation.groupsAvailable && notes >= 2),
      });
    }
    if (onRow) items.push({ id: 'unpick', label: '取消選取這步', icon: 'circle-dot', divider: true });
    items.push(
      { id: 'pick-all', label: '全選目前清單', icon: 'list-checks', divider: !onRow },
      { id: 'pick-end', label: '結束選取', icon: 'x' },
    );
    return items;
  }

  const menuItems = $derived.by<MenuItem[]>(() => {
    const target = menuStep;
    if (!target) return [];
    if (menuBulk) return bulkItems(!menu?.fromBar);
    // 分出與併入的線都看目前選的路線，選單只留標記本身。
    const items: MenuItem[] = [];
    if (pending) {
      const span = pendingSpan(target);
      items.push({ id: 'end', label: `標記分支終點（${annotation.rangeText(span.from, span.to)}）`, icon: 'flag' });
      if (target.key !== pending.key) items.push({ id: 'start', label: '改從這一步開始', icon: 'git-branch' });
      items.push({ id: 'cancel', label: '取消標記分支', icon: 'x' });
    } else if (!inTask) {
      items.push({ id: 'start', label: '標記為新分支起點', icon: 'git-branch' });
    }
    // 刪除這一步所在的分支（主線不能刪）。
    const owner = annotation.lineOfStep(target.note, target.part);
    if (owner !== MAIN_LINE) {
      items.push({ id: `delete:${owner}`, label: `刪除分支「${annotation.lineName(owner)}」`, icon: 'trash', danger: true });
    }
    if (annotation.groupsAvailable) {
      const note = target.note;
      const start = annotation.groupStartNote;
      const groupItems: MenuItem[] = [];
      if (start && start.id !== note.id) {
        const notes = annotation.notesBetween(start, note);
        const [first, last] = [notes[0], notes[notes.length - 1]].map((item) => annotation.noteNumber(item));
        groupItems.push({ id: 'group-end', label: `分組到這顆（第 ${first}–${last} 顆，${notes.length} 顆）`, icon: 'brackets' });
        groupItems.push({ id: 'group-restart', label: '改從這顆開始分組', icon: 'brackets' });
      }
      if (start) groupItems.push({ id: 'group-cancel', label: '取消分組', icon: 'x' });
      else groupItems.push({ id: 'group-start', label: '從這顆開始分組', icon: 'brackets' });
      for (const index of annotation.nearbyGroups(note)) {
        groupItems.push({ id: `group-in:${index}`, label: `加入分組「${annotation.groupName(index)}」`, icon: 'plus' });
      }
      for (const index of annotation.groupsOf(note)) {
        if (annotation.draft.groups[index]?.prefilled) {
          groupItems.push({ id: `group-confirm:${index}`, label: `確認分組「${annotation.groupName(index)}」`, icon: 'check' });
        }
      }
      for (const index of annotation.groupsOf(note)) {
        groupItems.push({ id: `group-out:${index}`, label: `移出分組「${annotation.groupName(index)}」`, icon: 'x' });
      }
      for (const index of annotation.groupsOf(note)) {
        groupItems.push({ id: `group-delete:${index}`, label: `刪除分組「${annotation.groupName(index)}」`, icon: 'trash', danger: true });
      }
      if (items.length > 0) groupItems[0].divider = true;
      items.push(...groupItems);
    }
    items.push(
      { id: 'pick', label: picking ? '加入選取' : '選取', icon: 'circle-check', divider: items.length > 0 },
      { id: 'pick-all', label: '全選目前清單', icon: 'list-checks' },
    );
    return items;
  });

  function openMenu(step: Step, event: MouseEvent) {
    event.preventDefault();
    menu = { stepKey: step.key, x: event.clientX, y: event.clientY };
  }

  /** 列上按選單鍵或 Shift+F10，和右鍵一樣打開選單；Ctrl+Space 加入或移出選取。 */
  function onRowKeydown(step: Step, event: KeyboardEvent) {
    if (event.key === ' ' && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      togglePick(step.key);
      return;
    }
    if (event.key !== 'ContextMenu' && !(event.key === 'F10' && event.shiftKey)) return;
    event.preventDefault();
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    menu = { stepKey: step.key, x: rect.left + 24, y: rect.bottom };
  }

  function selectMenu(id: string) {
    const target = menuStep;
    menu = null;
    if (!target) return;
    if (id.startsWith('pick') || id === 'unpick') {
      runPick(id, target);
      return;
    }
    const [action, line] = id.split(':');
    if (action === 'start') annotation.markStart(target);
    else if (action === 'end') finishBranch(target);
    else if (action === 'cancel') annotation.cancelMark();
    else if (action === 'delete') deleteBranch(line);
    else if (action === 'group-start' || action === 'group-end') markGroupAt(target.note);
    else if (action === 'group-restart') {
      annotation.cancelGroup();
      markGroupAt(target.note);
    } else if (action === 'group-cancel') cancelGroup();
    else if (action === 'group-confirm') annotation.confirmGroup(Number(line));
    else if (action === 'group-in') addToGroup(Number(line), target.note);
    else if (action === 'group-out') removeFromGroup(Number(line), target.note);
    else if (action === 'group-delete') removeGroup(Number(line));
  }

  // ---- 多選：比照左側譜面紀錄。Ctrl／⌘ 點選加入或移出、Shift 點選範圍、Ctrl+A 全選、Esc 結束。
  // 選取模式中點一下只切換選取，不換目前這一步；選取與批次動作放在 annotation（A／D 也要用）。
  const picking = $derived(annotation.picking);
  const pickedSet = $derived(new Set(annotation.picked));
  /**
   * Shift 範圍選取的起點與基底：選取中以最後一次 Ctrl 點選（或右鍵選取）的那一步為起點，
   * 範圍以外、在那之前就選好的步驟（基底）保留；連續 Shift 點選只調整範圍本身。
   * 不在選取模式時一律從目前這一步拉範圍。
   */
  let anchor: string | null = null;
  let base: string[] = [];

  /** 工具列顯示的步數；收起轉場期間維持最後的數字，不會閃成 0。 */
  let shownCount = $state(0);
  $effect(() => {
    if (annotation.picking && annotation.picked.length > 0) shownCount = annotation.picked.length;
  });

  // 結束選取（Esc、×、批次後清空、換譜）時忘掉起點，下次從目前這一步重新開始。
  $effect(() => {
    if (annotation.picking) return;
    anchor = null;
    base = [];
  });

  // 篩選換掉、步驟不在清單上時移出選取；全部移出就結束選取模式。
  $effect(() => {
    if (!annotation.picking) return;
    const keys = new Set(rows.map((step) => step.key));
    const kept = annotation.picked.filter((key) => keys.has(key));
    if (kept.length !== annotation.picked.length) annotation.setPicked(kept);
  });

  // 切到別的子分頁時清單不在畫面上，不留著看不見的選取（免得 A／D 標到它們）。
  $effect(() => {
    if (page !== 'label' && annotation.picking) annotation.endPicking();
  });

  /** 改變選取並把這一步當作下一次 Shift 範圍的起點。 */
  function setAnchor(key: string, keys: string[]) {
    annotation.setPicked(keys);
    anchor = key;
    base = keys;
  }

  function togglePick(key: string) {
    setAnchor(key, pickedSet.has(key) ? annotation.picked.filter((item) => item !== key) : [...annotation.picked, key]);
  }

  /** Shift 點選：起點到這一步（含兩端）加上基底。 */
  function pickRange(key: string) {
    if (!picking) {
      anchor = current?.key ?? null;
      base = [];
    }
    const order = rows.map((step) => step.key);
    const from = order.indexOf(anchor ?? '');
    const to = order.indexOf(key);
    if (from < 0 || to < 0) {
      setAnchor(key, [...new Set([...base, key])]);
      return;
    }
    const range = order.slice(Math.min(from, to), Math.max(from, to) + 1);
    annotation.setPicked([...new Set([...base, ...range])]);
  }

  function pickAll() {
    const keys = rows.map((step) => step.key);
    if (keys.length > 0) setAnchor(keys[0], keys);
  }

  /** 右鍵「選取」：進入選取模式並加入這一步。 */
  function startPicking(key: string) {
    const keys = picking ? annotation.picked : [];
    setAnchor(key, keys.includes(key) ? keys : [...keys, key]);
  }

  function onItemClick(step: Step, event: MouseEvent) {
    if (event.shiftKey) {
      // 不讓瀏覽器順便把兩次點選之間的文字反白。
      window.getSelection()?.removeAllRanges();
      pickRange(step.key);
      return;
    }
    if (event.ctrlKey || event.metaKey || picking) {
      togglePick(step.key);
      return;
    }
    annotation.selectStep(step);
  }

  /** 清單聚焦時 Ctrl+A 全選目前篩選後的步驟。 */
  function onListKeydown(event: KeyboardEvent) {
    if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'a') return;
    if (!(event.target instanceof HTMLElement) || !event.target.closest('.virtual')) return;
    event.preventDefault();
    pickAll();
  }

  function branchFromPicked() {
    const steps = annotation.pickedSteps;
    if (steps.length === 0) return;
    const branch = annotation.branchFromSteps(steps[0], steps[steps.length - 1]);
    if (branch) branchCreated(branch);
    else toasts.show({ id: 'branch-create', tone: 'warn', title: '無法建立分支', body: '選取的範圍內沒有可以分出的步驟。' });
  }

  function runPick(id: string, target: Step | null) {
    if (id === 'pick' && target) startPicking(target.key);
    else if (id === 'unpick' && target) togglePick(target.key);
    else if (id === 'pick-all') pickAll();
    else if (id === 'pick-end') annotation.endPicking();
    else if (id === 'pick-L') annotation.pickHand('L');
    else if (id === 'pick-R') annotation.pickHand('R');
    else if (id.startsWith('pick-conf-')) annotation.pickConfidence(id.slice('pick-conf-'.length) as Confidence);
    else if (id === 'pick-confirm') annotation.pickConfirm();
    else if (id === 'pick-clear') annotation.pickClear();
    else if (id === 'pick-group') groupPicked();
    else if (id === 'pick-branch') branchFromPicked();
  }

  /** 工具列的「更多」：批次選單貼在按鈕下方。 */
  function openBarMenu(event: MouseEvent) {
    const first = annotation.picked[0];
    if (!first) return;
    if (menu?.fromBar) {
      menu = null;
      return;
    }
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    menu = { stepKey: first, x: rect.left, y: rect.bottom + 4, fromBar: true };
  }

  // ---- 分組（以顆為單位）：畫在清單左側的軸上（打法分支圖的右邊），重疊的分組往右排 ----
  const groupStartNote = $derived(annotation.groupStartNote);
  /** 標分組時選到的另一顆，當作最後一顆的候選。 */
  const groupEnd = $derived(groupStartNote && note && note.id !== groupStartNote.id ? note : null);
  /** 標注分頁的按鍵提示（跟著設定裡改的快捷鍵；拿掉快捷鍵的那幾項不列）。 */
  const KEY_HINTS: { actions: ShortcutId[]; text: string }[] = [
    { actions: ['annot.left'], text: '左手' },
    { actions: ['annot.right'], text: '右手（Slide 起點與滑行分兩步）' },
    { actions: ['annot.allLeft', 'annot.allRight'], text: '整顆同一手' },
    { actions: ['annot.confidence'], text: '這一步的信心' },
    { actions: ['annot.confirm'], text: '確認這一步的預填' },
    { actions: ['annot.clear'], text: '清除' },
    { actions: ['annot.next'], text: '下一步未確認' },
  ];
  const keyHints = $derived(
    KEY_HINTS.map((hint) => ({ ...hint, actions: hint.actions.filter((action) => keymap.text(action)) })).filter(
      (hint) => hint.actions.length > 0,
    ),
  );
  const groupKey = $derived(keymap.text('annot.group'));

  const groupPending = $derived.by(() => {
    if (!groupStartNote) return null;
    const notes = annotation.notesBetween(groupStartNote, groupEnd ?? groupStartNote);
    return {
      first: annotation.noteNumber(notes[0]),
      last: annotation.noteNumber(notes[notes.length - 1]),
      count: notes.length,
    };
  });

  const GROUP_COLUMN = 10;
  /** 分組軸從列的左緣起算的位置：有打法分支圖時排在它右邊。 */
  const groupAxisLeft = $derived(hasBranches ? laneColumnWidth(laneCount) + 4 : 0);
  const groupColumns = $derived.by(() => {
    const columns = new Map<number, { column: number; alt: boolean }>();
    const ends: number[] = [];
    annotation.groupList.forEach(({ index, notes }, order) => {
      if (notes.length === 0) return;
      const first = annotation.noteNumber(notes[0]);
      const last = annotation.noteNumber(notes[notes.length - 1]);
      let column = ends.findIndex((end) => end < first);
      if (column < 0) {
        column = ends.length;
        ends.push(last);
      } else {
        ends[column] = last;
      }
      // 相鄰的分組換顏色，接在一起時也分得出來。
      columns.set(index, { column, alt: order % 2 === 1 });
    });
    return columns;
  });
  const groupColumnCount = $derived(Math.max(0, ...[...groupColumns.values()].map((item) => item.column + 1)));
  /** 清單每一列的分組條：上下列也在同一組就接起來；預填（還沒確認）的畫虛線。 */
  const rowBars = $derived(
    rows.map((step, index) =>
      annotation.groupsOf(step.note).map((group) => ({
        index: group,
        column: groupColumns.get(group)?.column ?? 0,
        alt: groupColumns.get(group)?.alt ?? false,
        prefilled: !!annotation.draft.groups[group]?.prefilled,
        up: index > 0 && annotation.groupsOf(rows[index - 1].note).includes(group),
        down: index + 1 < rows.length && annotation.groupsOf(rows[index + 1].note).includes(group),
      })),
    ),
  );
  /** 有名稱的分組在第一顆的第一步標出名稱。 */
  const groupLabels = $derived.by(() => {
    const map = new Map<string, string[]>();
    for (const { group, notes } of annotation.groupList) {
      if (!group.label || notes.length === 0) continue;
      map.set(notes[0].id, [...(map.get(notes[0].id) ?? []), group.label]);
    }
    return map;
  });

  /** 播放時間所在的步驟（最後一步時間不晚於目前時間的）。 */
  const currentKey = $derived.by(() => {
    const list = annotation.steps;
    let low = 0;
    let high = list.length - 1;
    let found = -1;
    const time = playback.time + 1e-6;
    while (low <= high) {
      const mid = (low + high) >> 1;
      if (list[mid].time <= time) {
        found = mid;
        low = mid + 1;
      } else {
        high = mid - 1;
      }
    }
    return found >= 0 ? list[found].key : null;
  });

  // ---- 清單只畫看得到的列：整首上千步一次全畫會讓切到標註分頁卡一下。
  // 列高固定兩種（有沒有旗標列），先算好每列的位置，捲動時只換可視範圍內的列。
  const ROW_HEIGHT = 28;
  const ROW_FLAGS_HEIGHT = 49;

  interface RowView {
    step: Step;
    index: number;
    human: NoteAnnotation | undefined;
    own: NoteAnnotation | undefined;
    text: string;
    first: boolean;
    number: number;
    differs: boolean;
    /** 不是「確定」時的信心。 */
    doubt: Confidence | null;
    memo: string | null;
    prefilled: boolean;
    /** 模型對預填的這隻手沒把握。空白的步驟不標，免得還沒標就先看到模型的意見。 */
    shaky: boolean;
    /** 剛剛由動態預填換過手的預填。 */
    followed: boolean;
    pendingStart: boolean;
    /** 標記指示檔：這一列是第幾段的開頭。 */
    section: number | null;
  }

  /** 步驟 → 第幾段（從 1 起，和播放列上的段數相同）。 */
  const sectionNumbers = $derived(
    new Map(labelTask.sections.flatMap(({ steps }, index) => steps.map((step) => [step.key, index + 1] as const))),
  );

  const rowViews = $derived.by<RowView[]>(() =>
    rows.map((step, index) => {
      const human = annotation.mark(step.note);
      const own = annotation.stepMark(step);
      const text = stepSummary(step, human);
      const first = step.part === 'hand' || !step.note.hasHead;
      const confidence = human ? stepConfidence(step.note, human, step.part) : 'sure';
      const prefilled = isPrefilledPart(own, step.part);
      const section = sectionNumbers.get(step.key) ?? null;
      return {
        step,
        index,
        human,
        own,
        text,
        first,
        number: annotation.noteNumber(step.note),
        differs: stepDiffers(step, own),
        doubt: confidence === 'sure' ? null : confidence,
        memo: first && human?.memo ? human.memo : null,
        prefilled,
        shaky: prefilled && annotation.doubtful.has(step.key),
        followed: prefilled && annotation.followed.has(step.key),
        pendingStart: pending?.key === step.key,
        section: index > 0 && sectionNumbers.get(rows[index - 1].key) === section ? null : section,
      };
    }),
  );

  const hasFlags = (row: RowView) =>
    row.differs || row.doubt !== null || row.memo !== null || row.prefilled || row.pendingStart || row.section !== null;

  const rowHeight = (row: RowView) => (hasFlags(row) ? ROW_FLAGS_HEIGHT : ROW_HEIGHT);

  /**
   * 目前這一步在清單的位置；盤面點選、快捷鍵前進或換篩選時捲進可視範圍。
   * 切換打法路線不捲（2026-11-08 使用者回報：在清單點線切換時會跳回選取那格）。
   */
  const focusIndex = $derived.by(() => {
    const key = current?.key;
    if (!key) return null;
    const index = rows.findIndex((step) => step.key === key);
    return index >= 0 ? index : null;
  });

  function describe(item: Note): string {
    return noteLabel(item, session.pathById);
  }

  function handText(value: TrackHand | undefined): string {
    if (!value) return '—';
    return value === 'LR' ? 'L+R' : value;
  }

  function stepValue(step: Step, value: Omit<NoteAnnotation, 'key'> | undefined): TrackHand | undefined {
    return step.part === 'hand' ? value?.hand : value?.track;
  }

  /** 清單上這一步的手：接觸只有一隻手；滑行另加換手。 */
  function stepSummary(step: Step, value: Omit<NoteAnnotation, 'key'> | undefined): string {
    const hand = stepValue(step, value);
    if (hand === undefined) return '';
    let text = handText(hand);
    if (step.part === 'track') for (const handover of value?.handovers ?? []) text += `→${handover.to}`;
    return text;
  }

  /** 列表上的手：起點／接觸，Slide 另加滑行與換手。 */
  function summary(item: Note, value: Omit<NoteAnnotation, 'key'> | undefined): string {
    if (!value) return '';
    const parts: string[] = [];
    const want = neededParts(item);
    if (want.hand) parts.push(handText(value.hand));
    if (want.track) {
      let track = handText(value.track);
      for (const handover of value.handovers ?? []) track += `→${handover.to}`;
      parts.push(want.hand ? `滑 ${track}` : track);
    }
    return parts.join(' ');
  }

  const inSlide = $derived(
    !!note &&
      note.kind === 'slide' &&
      note.motionStart !== null &&
      note.motionEnd !== null &&
      playback.time > note.motionStart &&
      playback.time < note.motionEnd,
  );

  /**
   * 這條 Slide 滑行時間的正中間（取到毫秒）。盤面上的滑星照滑行時間等速走，所以也是軌跡的正中間；
   * 「在正中間換手」用它，不用拖播放時間（2026-11-15 使用者要求）。沒有滑行區間時為 null。
   */
  const slideMiddle = $derived(
    note?.kind === 'slide' && note.motionStart !== null && note.motionEnd !== null && note.motionEnd > note.motionStart
      ? Math.round(((note.motionStart + note.motionEnd) / 2) * 1000) / 1000
      : null,
  );

  /** 這次換手是不是在正中間（容差和 addHandover 判斷同一時刻一樣是 1 毫秒）。 */
  function atMiddle(at: number): boolean {
    return slideMiddle !== null && Math.abs(at - slideMiddle) <= 1e-3;
  }

  function addMiddleHandover() {
    if (note && slideMiddle !== null) annotation.addHandover(note, slideMiddle);
  }

  function onHand(hand: Hand | undefined) {
    if (note) annotation.pick(note, 'hand', hand);
  }

  function onTrack(track: TrackHand | undefined) {
    if (note) annotation.pick(note, 'track', track);
  }

  /** 上一步／下一步；選到不用標的 Note 時，到前後最近的一段。 */
  function move(direction: 1 | -1) {
    if (current) annotation.step(direction);
    else labelTask.move(direction);
  }

  // ---- 備註 ----
  let rangeFrom = $state('');
  let rangeTo = $state('');
  let rangeMemo = $state('');

  function useLoopRange() {
    const from = playback.loopEnabled ? playback.loopStart : playback.time;
    const to = playback.loopEnabled ? playback.loopEnd : playback.time;
    rangeFrom = from.toFixed(3);
    rangeTo = to.toFixed(3);
  }

  const rangeValid = $derived(
    rangeMemo.trim() !== '' && Number.isFinite(Number.parseFloat(rangeFrom)) && Number.isFinite(Number.parseFloat(rangeTo)),
  );

  function addRange() {
    if (!rangeValid) return;
    annotation.addRange(Number.parseFloat(rangeFrom), Number.parseFloat(rangeTo), rangeMemo);
    rangeMemo = '';
  }

  // ---- 一次清除 ----
  type ClearScope = 'hands' | 'memos' | 'all';
  /** 清除要按兩次：第一次只切成確認狀態。 */
  let confirmingClear = $state<ClearScope | null>(null);
  const counts = $derived.by(() => {
    void annotation.draft.updatedAt;
    return annotation.counts();
  });
  const CLEAR_TEXT: Record<ClearScope, { button: string; ask: (c: { hands: number; memos: number; branches: number }) => string }> = {
    hands: { button: '清除所有手順標注', ask: (c) => `清除 ${c.hands} 顆的手順？備註會保留。` },
    memos: { button: '清除所有備註', ask: (c) => `清除 ${c.memos} 則備註？手順會保留。` },
    all: {
      button: '全部清除',
      ask: (c) =>
        `清除全部手順（${c.hands} 顆）與備註（${c.memos} 則）${c.branches > 0 ? `，連同 ${c.branches} 條打法分支` : ''}？`,
    },
  };

  async function askClear(scope: ClearScope) {
    confirmingClear = scope;
    await tick();
    // 焦點先放在「取消」，誤按 Enter 不會直接清掉。
    document.querySelector<HTMLElement>('.clear-confirm .btn:not(.btn--danger)')?.focus();
  }

  function runClear(scope: ClearScope) {
    confirmingClear = null;
    const before = annotation.clearAll(scope);
    toasts.show({
      id: 'annotation-clear',
      tone: 'ok',
      title: scope === 'hands' ? '已清除手順標注' : scope === 'memos' ? '已清除備註' : '已全部清除',
      body: '按「復原」可以還原。',
      action: { label: '復原', run: () => annotation.restore(before) },
    });
  }

  // ---- 分享 ----
  let importText = $state('');
  let importMode = $state<'fill' | 'replace'>('fill');
  let importMessage = $state<{ tone: 'ok' | 'error'; text: string } | null>(null);
  let importing = $state(false);
  let fileInput = $state<HTMLInputElement | null>(null);

  async function copyAll() {
    const text = await annotation.exportText();
    if (!text) return;
    const ok = await copyText(text);
    toasts.show({
      id: 'annotation-copy',
      tone: ok ? 'ok' : 'error',
      title: ok ? '已複製標注' : '無法寫入剪貼簿',
      body: ok ? `${stats.done} 顆已確認，連同原譜一起，可以直接貼給其他人。` : '請改用匯出檔案。',
    });
  }

  async function download() {
    const text = await annotation.exportText();
    if (!text) return;
    try {
      const path = await saveExport(text, fileName(annotation.draft.title));
      if (path) showSaved('annotation-save', '已匯出標注檔', path);
    } catch (error) {
      toasts.show({ id: 'annotation-save', tone: 'error', title: '匯出失敗', body: String(error) });
    }
  }

  async function pickFile(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    importText = await file.text();
    input.value = '';
  }

  async function runImport() {
    importMessage = null;
    const parsed = parseFile(importText);
    if (!parsed.ok) {
      importMessage = { tone: 'error', text: parsed.error };
      return;
    }
    importing = true;
    try {
      const result = await annotation.importFile(parsed.file, { mode: importMode, skipped: parsed.skipped });
      importMessage = { tone: result.ok ? 'ok' : 'error', text: result.text };
      if (result.ok) importText = '';
    } finally {
      importing = false;
    }
  }

  // ---- 比對 ----
  const evaluation = $derived(annotation.evaluation);
  /** 模型選單對齊這一列（選單和側欄內容同寬，卡片才會是參數頁的半寬）。 */
  let compareRow: HTMLElement | null = $state(null);
  const scoring = $derived(scoringOf(session.config));
  /** 正在做的事；有暫存時結果照樣顯示，這行說明它是暫存的。 */
  const compareBusy = $derived(
    session.phase === 'analyzing'
      ? '正在分析這個模型'
      : session.fetching
        ? '正在載入這個模型的分析'
        : annotation.evaluating
          ? '正在比對'
          : null,
  );
  const compareStatus = $derived.by(() => {
    if (compareBusy) return evaluation ? `先顯示暫存的結果，${compareBusy}…` : `${compareBusy}…`;
    if (evaluation && annotation.evaluationOutdated) {
      return '標注在這次比對之後改過，這是之前的結果；按「重新比對」更新。';
    }
    return '';
  });

  /** 比對頁換模型：和參數頁同一個設定，盤面與比對一起換（見 annotation.compareWith）。 */
  function switchModel(choice: ScoringChoice) {
    if (showingHuman) {
      session.showHuman(null);
      toasts.dismiss('human-view');
    }
    void annotation.compareWith(choice);
  }
  /** 吻合百分比（一位小數）；沒有可比對的步驟時為 null。 */
  function agreementRate(agreed: number, compared: number): number | null {
    return compared > 0 ? Math.round((1000 * agreed) / compared) / 10 : null;
  }
  const agreement = $derived(evaluation ? agreementRate(evaluation.agreed, evaluation.compared) : null);
  /**
   * 有打法分支時 Rust 每段挑一種走法，採用整首吻合率最高的組合（chosenRoutes，全走主線時為空）。
   * 2026-11-09 以前的暫存只有 route（整首一條），再更早的都沒有，等同主線。
   */
  const chosenIds = $derived(
    evaluation?.chosenRoutes ?? (evaluation?.route && evaluation.route !== MAIN_LINE ? [evaluation.route] : []),
  );
  const chosenPicks = $derived(annotation.chosenPicks(chosenIds));
  const routeScores = $derived(evaluation?.routeScores ?? []);
  const chosenName = $derived(
    chosenIds.length === 0
      ? MAIN_NAME
      : chosenIds.map((id) => annotation.optionName(id, routeScores.find((item) => item.id === id)?.name)).join('、'),
  );
  /** 採用的走法都還在、但目前路線不是這樣走：可以切過去看那些標註（路線改成採用的組合）。 */
  const canSwitchToChosen = $derived(chosenIds.every((id) => annotation.optionExists(id)) && !annotation.isRoute(chosenPicks));
  const gap = $derived(
    evaluation?.model && evaluation.human ? evaluation.human.cost - evaluation.model.cost : null,
  );
  const infeasible = $derived(evaluation?.diagnostics.find((item) => item.code === 'annotation_infeasible') ?? null);
  /** 照標註走不下去、先擱著那幾顆標記照模型的手接下去的地方（Rust 依時間先後列出）。 */
  const skipped = $derived(evaluation?.diagnostics.filter((item) => item.code === 'annotation_skipped') ?? []);
  /** 模型本身走不下去、兩邊都先略過不比對的地方（部分解，Rust 依時間先後列出）。 */
  const modelSkipped = $derived(evaluation?.diagnostics.filter((item) => item.code === 'model_skipped') ?? []);
  const showingHuman = $derived(session.humanView !== null && session.humanView === evaluation?.humanSolution);

  /** 擱著的那幾顆：音符說明，與標記者原本標的手（照比對採用的路線；接觸優先，沒有就看滑行）。 */
  function skippedNotes(ids: string[]): { what: string; hands: string } {
    const notes = ids.map((id) => session.noteById.get(id)).filter((note): note is Note => note !== undefined);
    const hands = new Set<TrackHand>();
    for (const note of notes) {
      const mark = annotation.markOnRoute(note, chosenPicks);
      const hand = mark?.hand ?? mark?.track;
      if (hand) hands.add(hand);
    }
    return {
      what: notes.length > 0 ? notes.map(describe).join('、') : ids.join('、'),
      hands: [...hands].map(handText).join('、'),
    };
  }

  /** 模型略過的那一處：有起點的 Slide 分成起點／滑行說（取自目前模型方案的 skipped，對不上時只寫音符）。 */
  function modelSkippedText(item: Diagnostic): string {
    const at = item.timeSeconds ?? Number.NaN;
    const parts = (modelSolution?.skipped ?? []).filter(
      (part) => item.noteIds.includes(part.noteId) && Math.abs(part.timeSeconds - at) < 1e-6,
    );
    if (parts.length === 0) return skippedNotes(item.noteIds).what;
    return parts.map((part) => skippedPartLabel(part, session.noteById.get(part.noteId), session.pathById)).join('、');
  }

  /** 畫面上出現的「走不下去」提示標題，依畫面順序；有任何一項才顯示複製除錯資訊。 */
  const compareAlerts = $derived.by(() => {
    const titles: string[] = [];
    if (modelSkipped.length > 0) titles.push(COMPARE_ALERT_TITLE.modelSkipped(modelSkipped.length));
    if (skipped.length > 0 && evaluation?.humanSolution) titles.push(COMPARE_ALERT_TITLE.skipped(skipped.length));
    if (infeasible) titles.push(COMPARE_ALERT_TITLE.infeasible);
    return titles;
  });

  /** 比對回報：版本、畫面上的提示與清單、參數、原始診斷，最後是完整標註檔（同「複製標註」）。 */
  async function compareReport(): Promise<string | null> {
    const result = evaluation;
    if (!result) return null;
    const annotationJson = await annotation.exportText();
    if (!annotationJson) return null;
    await updateState.init();
    const version = await appVersion();
    const spot = (item: Diagnostic, what: string): CompareSpot => ({
      timeSeconds: item.timeSeconds,
      noteIds: item.noteIds,
      what,
      hands: skippedNotes(item.noteIds).hands,
    });
    const routeIds = [...annotation.routeLines];
    return buildCompareReport({
      versionLines: versionInfoLines({
        appVersion: version,
        desktop: session.desktop,
        distribution: updateState.label,
        solverRevision: SOLVER_REVISION,
        config: session.config,
      }),
      stairFlow: session.config.stairFlow,
      title: annotation.draft.title,
      requestId: result.requestId,
      status: result.status,
      statusLine: compareStatus,
      error: annotation.evaluationError,
      firstSeconds: session.result?.firstSeconds ?? session.firstSeconds,
      hasBranches,
      currentRoute:
        routeIds.length > 0 ? `${routeIds.map((id) => annotation.lineName(id)).join('＋')}（其餘段落走${MAIN_NAME}）` : MAIN_NAME,
      activeLine: annotation.lineName(annotation.draft.active),
      chosenRoute: chosenName,
      routeScores: routeScores.map((item) => ({
        name: annotation.optionName(item.id, item.name),
        agreed: item.agreed,
        compared: item.compared,
        chosen: item.id === MAIN_LINE ? chosenIds.length === 0 : chosenIds.includes(item.id),
      })),
      alerts: compareAlerts,
      infeasible,
      skipped: skipped.map((item) => spot(item, skippedNotes(item.noteIds).what)),
      modelSkipped: modelSkipped.map((item) => spot(item, modelSkippedText(item))),
      summary: {
        labeled: result.labeled,
        matched: result.matched,
        unmatchedKeys: result.unmatchedKeys,
        agreed: result.agreed,
        compared: result.compared,
        modelCost: result.model?.cost ?? null,
        humanCost: result.human?.cost ?? null,
        divergences: result.divergences.length,
      },
      config: $state.snapshot(session.requestConfig) as typeof session.requestConfig,
      diagnostics: $state.snapshot(result.diagnostics) as Diagnostic[],
      notes: session.chart?.notes ?? [],
      source: session.result?.source ?? session.source,
      annotationJson,
    });
  }

  function seekTo(time: number, noteId?: string) {
    if (noteId) session.selectNote(noteId);
    playback.seek(time);
  }

  function toggleHumanView() {
    if (showingHuman) {
      session.showHuman(null);
      toasts.dismiss('human-view');
      return;
    }
    if (!evaluation?.humanSolution) return;
    session.showHuman(evaluation.humanSolution);
    toasts.show({
      id: 'human-view',
      tone: 'info',
      title: '盤面顯示：照真人標注的打法',
      body:
        skipped.length > 0
          ? '這是依標注手順求出的動作，不是模型候選；略過的幾處照模型的手。'
          : '這是依標注手順求出的動作，不是模型候選。',
      sticky: true,
      action: {
        label: '回到模型方案',
        run: () => {
          session.showHuman(null);
          toasts.dismiss('human-view');
        },
      },
    });
  }
</script>

<div class="annotate" bind:clientHeight={panelHeight}>
  <header class="head" bind:offsetHeight={headHeight}>
    <div class="row">
      <h2 class="title">真人手順標注</h2>
      <span class="spacer"></span>
      <span class="small muted mono" title={inTask ? '這首已標／要標的步驟' : '已確認／全部 Notes'}>{stats.done}／{stats.total}</span>
      <button
        class="btn"
        onclick={() => void videoSync.open()}
        title={annotation.draft.video ? `對照影片：${annotation.draft.video.title}` : '開啟影片視窗，對照真人手元影片標注'}
      >
        <Icon name="video" size={14} />影片同步
      </button>
    </div>
    <div class="bar-track" role="progressbar" aria-label="標注進度" aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100}>
      <div class="bar-fill" style={`width:${percent}%`}></div>
    </div>
    {#if stats.prefilled > 0}
      <p class="xsmall muted">另有 {stats.prefilled} 顆還有模型預填，確認後才算真人資料。</p>
    {/if}
    {#if !inTask}
      <div class="views seg seg--soft" role="group" aria-label="標注面板" use:segmented>
        {#each VIEWS as item (item.id)}
          <button class="view seg-btn" aria-pressed={view === item.id} onclick={() => (view = item.id)}>{item.label}</button>
        {/each}
      </div>
    {/if}
  </header>

  {#if !session.chart}
    <div class="section">
      <p class="small muted">先在左側開啟或新增譜面並完成分析，才能開始標注。<span class="help">也可以到「分享」匯入別人給的標注檔，會連同原譜一起建立紀錄。</span></p>
    </div>
  {:else if !annotation.keysReady}
    <div class="section stack-sm">
      <p class="small">這份分析來自舊版核心，缺少 Note 定位鍵，無法對應標注。</p>
      <button class="btn" onclick={() => void session.analyze()}>
        <Icon name="refresh-cw" size={14} />重新生成
      </button>
    </div>
  {:else if !records.activeId}
    <div class="section">
      <p class="small muted"><span class="help">標注會存在譜面紀錄裡。</span>請先從左側清單開啟一筆紀錄。</p>
    </div>
  {/if}

  {#if page === 'label' && session.chart && annotation.keysReady}
    <div class="upper scroll">
      <section class="section editor" aria-label="目前 Note">
        {#if hasBranches && note}
          <div class="route">
            <span class="field-label">這一步的打法</span>
            {#if stepLines.length > 1}
              <LineChips
                lines={stepLines}
                current={stepLine}
                label="這一步的打法，按下這一段改走那條線"
                onPick={(line) => current && annotation.pickLine(line, current.time)}
              />
              {#if keymap.text('annot.lineNext')}<span class="xsmall muted help"><Keys action="annot.lineNext" /> 切換</span>{/if}
            {:else}
              <span class="small">只有{annotation.lineName(stepLine)}</span>
            {/if}
            {#if splitText}
              <span class="xsmall muted split-note">{splitText}</span>
            {/if}
          </div>
        {/if}
        {#if note}
          <div class="row">
            <button class="btn btn--icon" use:bounce={-1} onclick={() => move(-1)} aria-label="上一步" title="上一步">
              <Icon name="chevron-left" size={14} />
            </button>
            <div class="note-title">
              <span class="mono small">{formatClock(current?.time ?? note.timeSeconds)}</span>
              <strong>{current ? stepLabel(current, session.pathById) : describe(note)}</strong>
            </div>
            <button class="btn btn--icon" use:bounce={1} onclick={() => move(1)} aria-label="下一步" title="下一步">
              <Icon name="chevron-right" size={14} />
            </button>
          </div>

          {#if need.hand}
            <div class="line" class:is-active={split && current?.part === 'hand'}>
              <button class="line-label" onclick={() => annotation.select(note!, 'hand')} disabled={!split} title={split ? '切到起點這一步' : undefined}>
                {note.kind === 'slide' ? '起點' : '手'}
              </button>
              <div class="choices" role="group" aria-label={note.kind === 'slide' ? '起點觸碰的手' : '接觸的手'}>
                <button class="btn choice left" aria-pressed={mark?.hand === 'L'} onclick={() => onHand('L')}>左 L</button>
                <button class="btn choice right" aria-pressed={mark?.hand === 'R'} onclick={() => onHand('R')}>右 R</button>
                <button class="btn btn--icon" onclick={() => onHand(undefined)} disabled={!mark?.hand} aria-label="清除" title="清除">
                  <Icon name="x" size={14} />
                </button>
              </div>
            </div>
          {/if}

          {#if need.track}
            <div class="line" class:is-active={split && current?.part === 'track'}>
              <button class="line-label" onclick={() => annotation.select(note!, 'track')} disabled={!split} title={split ? '切到滑行這一步' : undefined}>
                滑行
              </button>
              <div class="choices" role="group" aria-label="開始滑行的手">
                <button class="btn choice left" aria-pressed={mark?.track === 'L'} onclick={() => onTrack('L')}>左 L</button>
                <button class="btn choice right" aria-pressed={mark?.track === 'R'} onclick={() => onTrack('R')}>右 R</button>
                {#if wifi}
                  <button class="btn choice" aria-pressed={mark?.track === 'LR'} onclick={() => onTrack('LR')} title="兩手一起（2+1）">L+R</button>
                {/if}
                <button class="btn btn--icon" onclick={() => onTrack(undefined)} disabled={!mark?.track} aria-label="清除" title="清除">
                  <Icon name="x" size={14} />
                </button>
              </div>
            </div>
            {#if mark?.track !== 'LR'}
              <div class="line">
                <span class="line-label">換手</span>
                <div class="stack-sm grow">
                  {#each mark?.handovers ?? [] as handover, index (index)}
                    <div class="row small">
                      <button class="linkish mono" onclick={() => seekTo(handover.at)}>{formatClock(handover.at)}</button>
                      {#if atMiddle(handover.at)}<span class="muted">正中間</span>{/if}
                      <span>換到 {handover.to === 'L' ? '左手' : '右手'}</span>
                      <span class="spacer"></span>
                      <button class="btn btn--icon" onclick={() => annotation.removeHandover(note, index)} aria-label="移除這次換手" title="移除">
                        <Icon name="trash" size={14} />
                      </button>
                    </div>
                  {/each}
                  <div class="row row-wrap">
                    <button
                      class="btn"
                      disabled={!inSlide}
                      onclick={() => annotation.addHandover(note, Math.round(playback.time * 1000) / 1000)}
                      title="把播放時間拖到換手的那一刻再按"
                    >
                      <Icon name="plus" size={14} />在 {formatClock(playback.time)} 換手
                    </button>
                    {#if slideMiddle !== null}
                      {@const taken = (mark?.handovers ?? []).some((item) => atMiddle(item.at))}
                      <button
                        class="btn"
                        disabled={taken}
                        onclick={addMiddleHandover}
                        title={taken ? '正中間已經有換手' : `在滑行時間的正中間（${formatClock(slideMiddle)}）換手，不用拖播放時間`}
                      >
                        <Icon name="plus" size={14} />在正中間換手
                      </button>
                    {/if}
                  </div>
                  {#if !inSlide}
                    <span class="field-hint">播放時間要在這條 Slide 的滑行期間內。</span>
                  {/if}
                </div>
              </div>
            {/if}
          {/if}

          <!-- 有起點的 Slide 起點與滑行各有自己的信心，例如起點確定、滑行兩手皆可。 -->
          {#each parts as part (part)}
            <div class="line" class:is-active={split && current?.part === part}>
              <span class="line-label">{!split ? '信心' : part === 'hand' ? '起點信心' : '滑行信心'}</span>
              <div class="choices" role="group" aria-label={!split ? '信心程度' : part === 'hand' ? '起點的信心' : '滑行的信心'}>
                {#each CONFIDENCES as value (value)}
                  <button
                    class="btn choice"
                    aria-pressed={!!mark && annotation.confidenceOf(note, part) === value}
                    onclick={() => note && annotation.setConfidence(note, value, part)}
                  >
                    {CONFIDENCE_LABEL[value]}
                  </button>
                {/each}
              </div>
            </div>
          {/each}

          {#if parts.length === 0}
            <div class="row row-wrap small">
              <span class="muted">這顆不用標。</span>
              <button class="btn" onclick={() => annotation.selectFirst()}>
                <Icon name="crosshair" size={14} />回到要標的地方
              </button>
            </div>
          {:else}
            <label class="field">
              <span class="field-label">備註</span>
              <textarea
                class="input memo"
                rows="2"
                placeholder="為什麼這樣打、別的打法…"
                value={mark?.memo ?? ''}
                oninput={(event) => note && annotation.setMemo(note, event.currentTarget.value)}
              ></textarea>
            </label>

            <div class="row row-wrap small">
              {#if prefillText}
                <span class="badge badge--quiet">{prefillText}</span>
                <button class="btn" onclick={() => note && annotation.confirm(note)}>
                  <Icon name="check" size={14} />確認
                </button>
              {/if}
              {#if modelMarks.get(note.id)}
                <span class="muted">模型：{summary(note, modelMarks.get(note.id)) || '—'}</span>
              {/if}
              <span class="spacer"></span>
              <button class="btn btn--ghost" onclick={() => note && annotation.clear(note)} disabled={!mark}>清除這顆</button>
            </div>
          {/if}
        {:else}
          <p class="small muted">
            在盤面或下方清單點選 Note{#if keymap.text('annot.next')}<span class="help">，或按 {keymap.text('annot.next')} 跳到下一顆還沒確認的 Note</span>{/if}。
          </p>
        {/if}
        <p class="xsmall muted keys help">
          {#each keyHints as hint, index (hint.text)}{index > 0 ? '　' : ''}{#each hint.actions as action, at (action)}{#if at > 0}/{/if}<Keys {action} />{/each} {hint.text}{/each}<br />
          清單上 <kbd>Ctrl</kbd>／<kbd>Shift</kbd>+點選可以多選，選取時{#if keymap.text('annot.left') || keymap.text('annot.right')}
            <Keys action="annot.left" />{#if keymap.text('annot.left') && keymap.text('annot.right')}/{/if}<Keys action="annot.right" /> 一次標全部選取、{:else}用右鍵選單標全部選取、{/if}<kbd>Esc</kbd> 結束
        </p>
      </section>

      <section class="section tools" aria-label="批次工具">
        {#if !inTask}
          <div class="row row-wrap">
            <button class="btn" disabled={!modelSolution} onclick={() => {
              const count = annotation.prefillFromModel();
              const gaps = skippedSpots(modelSolution?.skipped).length;
              toasts.show({
                id: 'annotation-prefill',
                tone: 'ok',
                title: `已預填 ${count} 顆`,
                body:
                  gaps > 0
                    ? `預填只是草稿，逐步確認或修改後才算真人資料。模型走不下去的 ${gaps} 處先略過，那幾步沒有預填。`
                    : '預填只是草稿，逐步確認或修改後才算真人資料。',
              });
            }}>
              <Icon name="zap" size={14} />用模型預填空白
            </button>
            <button class="btn" disabled={stats.prefilled === 0} onclick={() => annotation.confirmAll()}>
              <Icon name="check" size={14} />全部確認
            </button>
            <button class="btn btn--ghost" disabled={stats.prefilled === 0} onclick={() => annotation.clearPrefilled()}>清除預填</button>
          </div>
          <!-- 分組也能先自動切一份草稿（依手的動作），清單左側畫成虛線，確認後才算真人分組。 -->
          <div class="row row-wrap">
            <button
              class="btn"
              disabled={!session.desktop || !annotation.groupsAvailable}
              onclick={prefillGroups}
              title={!session.desktop
                ? '瀏覽器預覽沒有 Rust 核心，請改用桌面版'
                : annotation.groupsAvailable
                  ? '依手的動作切一份分組草稿：手跳得遠的地方切開、接 Hold 的那顆跟著 Hold。已經在分組裡的 Notes 不動'
                  : '目前的結果不是這筆紀錄的原文，無法分組'}
            >
              <Icon name="brackets" size={14} />自動預填分組
            </button>
            <button class="btn" disabled={annotation.prefilledGroups === 0} onclick={confirmAllGroups}>
              <Icon name="check" size={14} />全部確認分組
            </button>
            <button class="btn btn--ghost" disabled={annotation.prefilledGroups === 0} onclick={clearPrefilledGroups}>清除預填分組</button>
          </div>
        {/if}
        <label class="check">
          <input type="checkbox" checked={annotation.autoAdvance} onchange={(event) => annotation.setAutoAdvance(event.currentTarget.checked)} />
          <span>
            標完自動跳到下一步
            {#if !inTask}<span class="field-hint help">清單篩選「模型沒把握」時，跳到下一個沒把握的步驟。</span>{/if}
          </span>
        </label>
        {#if !inTask}
          <label class="check" title="改了左右手後，後面還沒確認的預填會重新判斷，該換手的一起換">
            <input type="checkbox" checked={annotation.follow} onchange={(event) => annotation.setFollow(event.currentTarget.checked)} />
            <span>
              動態預填
              <span class="field-hint help">照你改的手重新判斷後面的預填，確認過的不動。</span>
            </span>
          </label>
          {#if !annotation.followReady && stats.prefilled > 0}
            <!-- 關掉時留著這一行的位置：少一行，捲到底的面板會往下移，再點一次就按到上面那個開關。 -->
            <p class="xsmall muted" style:visibility={annotation.follow ? null : 'hidden'}>
              {session.desktop ? '動態預填要用 TemotoAI-3 分析的結果。' : '瀏覽器預覽沒有 Rust 核心，不能用動態預填。'}
            </p>
          {/if}
        {/if}
      </section>
    </div>

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="lower" style={`height:${shownList}px`} onkeydown={onListKeydown}>
      <ResizeHandle
        label="調整標注清單高度"
        side="top"
        value={shownList}
        min={LIST_MIN}
        max={listMax}
        defaultValue={LIST_DEFAULT}
        direction={-1}
        onChange={setListHeight}
      />
      <!-- 篩選列與選取工具列疊在同一格互換（和左側譜面紀錄同樣的轉場），高度不變，清單不會跳動。 -->
      <div class="list-head">
        <div class="head-layer head-filter" class:is-shut={picking} inert={picking}>
          <Dropdown
            options={filters}
            value={annotation.filter}
            onChange={(next) => (annotation.filter = next)}
            label="篩選"
            align="start"
          />
          <span class="xsmall muted">{rows.length} 步</span>
          {#if pending}
            <span class="badge" role="status">選取分支終點</span>
            <span class="spacer"></span>
            <button class="btn btn--ghost" onclick={() => annotation.cancelMark()} title="取消標記分支（Esc）">取消</button>
          {:else if annotation.followed.size > 0}
            <!-- 寫在清單上方，不用通知：通知會蓋住剛換掉的那幾列。 -->
            <span class="spacer"></span>
            <span class="badge" role="status">動態預填 {annotation.followed.size} 步</span>
            <button class="btn btn--ghost" onclick={() => annotation.undoFollow()} title="只把動態預填換過的步驟換回來，你改的那一步不變">復原</button>
          {/if}
        </div>
        <div class="head-layer head-bar" class:is-shut={!picking} inert={!picking}>
          <div class="selection" role="toolbar" aria-label="選取的步驟">
            <span class="small selection-count">已選 <strong>{shownCount}</strong> 步</span>
            <span class="spacer"></span>
            {#if !inTask}
              <button
                class="btn pick-action"
                disabled={!annotation.groupsAvailable || pickedNotes < 2}
                onclick={groupPicked}
                title={annotation.groupsAvailable ? '選到的 Notes 建成一組（可以不相連，至少兩顆）' : '目前的結果不是這筆紀錄的原文，無法分組'}
              >
                <Icon name="brackets" size={14} />分組
              </button>
              <button
                class="btn pick-action"
                disabled={!records.activeId || annotation.picked.length === 0}
                onclick={branchFromPicked}
                title="以選取中最早到最晚的步驟為範圍建立打法分支"
              >
                <Icon name="git-branch" size={14} />分支
              </button>
            {/if}
            <button
              class="btn btn--icon"
              class:is-open={menu?.fromBar}
              onclick={openBarMenu}
              aria-label="其他批次動作"
              aria-haspopup="menu"
              aria-expanded={!!menu?.fromBar}
              title="左右手、信心、確認預填、清除手…"
            >
              <Icon name="more-horizontal" size={15} />
            </button>
            <button class="btn btn--icon" onclick={() => annotation.endPicking()} aria-label="結束選取" title="結束選取（Esc）">
              <Icon name="x" size={15} />
            </button>
          </div>
        </div>
      </div>
      {#if pending}
        <div class="mark-bar">
          <span class="small">
            {endCandidate
              ? `${annotation.rangeText(pendingRange.from, pendingRange.to)}，共 ${annotation.stepsIn(pendingRange.from, pendingRange.to).length} 步，從${annotation.lineName(annotation.pendingFromLine)}分出`
              : `起點：第 ${annotation.stepRef(pending)} 顆，從${annotation.lineName(annotation.pendingFromLine)}分出。點選要結束的那一步，或在那一列按右鍵。要併入別條線就先切換路線。`}
          </span>
          {#if endCandidate}
            <span class="spacer"></span>
            <button class="btn btn--primary" onclick={() => endCandidate && finishBranch(endCandidate)}>
              <Icon name="flag" size={14} />標記新分支終點（第 {annotation.stepRef(endCandidate)} 顆，併入{annotation.lineName(endInto)}）
            </button>
          {/if}
        </div>
      {/if}
      {#if groupPending}
        <!-- 浮在清單標題列上方，不佔版面：標分組時清單不會被往下推。 -->
        <div class="group-hint" role="status">
          <span class="small">
            {groupEnd
              ? `分組：第 ${groupPending.first}–${groupPending.last} 顆（${groupPending.count} 顆）`
              : `分組：第 ${groupPending.first} 顆起，選最後一顆${groupKey ? `按 ${groupKey}` : '按右鍵「分組到這顆」'}`}
          </span>
          <span class="spacer"></span>
          {#if groupEnd}
            <button class="btn btn--primary" onclick={() => markGroupAt(groupEnd)}>
              <Icon name="brackets" size={14} />建立
            </button>
          {/if}
          <button class="btn btn--icon" onclick={cancelGroup} aria-label="取消分組" title="取消分組（Esc）">
            <Icon name="x" size={14} />
          </button>
        </div>
      {/if}
      <VirtualList
        class="list"
        items={rowViews}
        heightOf={rowHeight}
        keyOf={(row) => row.step.key}
        {focusIndex}
        focusToken={`${annotation.recordId}|${annotation.filter}`}
        label="Notes 標注清單"
      >
        {#snippet row(row: RowView, _index: number, style: string)}
          {@const step = row.step}
          <button
            class="item"
            class:is-pending={(!!pending && inBranch(pendingRange, step.time)) ||
              (!!groupPending &&
                annotation.noteNumber(step.note) >= groupPending.first &&
                annotation.noteNumber(step.note) <= groupPending.last)}
            class:is-selected={current?.key === step.key}
            class:is-picked={picking && pickedSet.has(step.key)}
            class:is-current={currentKey === step.key}
            data-step={step.key}
            style={`${style}${
              hasBranches || groupColumnCount > 0
                ? `;padding-left:calc(var(--space-4) + ${
                    (hasBranches ? laneColumnWidth(laneCount) + 8 : 0) +
                    (groupColumnCount > 0 ? groupColumnCount * GROUP_COLUMN + (hasBranches ? 0 : 4) : 0)
                  }px)`
                : ''
            }`}
            role="option"
            aria-selected={current?.key === step.key}
            onclick={(event) => onItemClick(step, event)}
            oncontextmenu={(event) => openMenu(step, event)}
            onkeydown={(event) => onRowKeydown(step, event)}
          >
            {#if listLanes[row.index]}<LaneGraph row={listLanes[row.index]} lanes={laneCount} time={step.time} />{/if}
            {#each rowBars[row.index] ?? [] as bar (bar.index)}
              <span
                class="group-bar"
                class:is-alt={bar.alt}
                class:is-prefilled={bar.prefilled}
                class:joins-up={bar.up}
                class:joins-down={bar.down}
                style={`left:calc(var(--space-4) + ${groupAxisLeft + bar.column * GROUP_COLUMN + 3}px)`}
                title={`分組「${annotation.groupName(bar.index)}」${bar.prefilled ? '（預填，還沒確認）' : ''}`}
              ></span>
            {/each}
            <!-- 有起點的 Slide 分兩步標：滑行那一列是同一顆的第二步，編號前加箭頭區分。 -->
            <span class="mono xsmall muted num" title={row.first ? `第 ${row.number} 顆` : `第 ${row.number} 顆的滑行（同一顆的第二步）`}>
              {row.first ? row.number : `↳${row.number}`}
            </span>
            <span class="mono xsmall muted time">{formatClock(step.time)}</span>
            <span class="what small">
              {stepLabel(step, session.pathById)}{#if picking && pickedSet.has(step.key)}<span class="sr-only">（已選取）</span>{/if}
            </span>
            <span class="hands small mono" class:is-prefilled={row.prefilled} class:is-empty={!row.text}>
              {row.text || '未標'}
            </span>
            <span class="flags xsmall">
              {#if row.section !== null}<span class="badge badge--quiet">第 {row.section} 段</span>{/if}
              {#if row.differs}<span class="badge" title="與模型方案不同">≠模型</span>{/if}
              {#if row.doubt}<span class="badge badge--quiet">{CONFIDENCE_LABEL[row.doubt]}</span>{/if}
              {#if row.memo}<span class="badge badge--quiet" title={row.memo}>備註</span>{/if}
              {#if row.followed}<span class="badge">動態預填</span>
              {:else if row.prefilled}<span class="badge badge--quiet">預填</span>{/if}
              {#if row.shaky}<span class="badge">沒把握</span>{/if}
              {#if row.pendingStart}<span class="badge">分支起點</span>{/if}
              {#if groupStartNote?.id === step.note.id && row.first}<span class="badge">分組第一顆</span>{/if}
              {#if row.first}
                {#each groupLabels.get(step.note.id) ?? [] as label (label)}<span class="badge badge--quiet group-label">{label}</span>{/each}
              {/if}
            </span>
          </button>
        {/snippet}
        {#snippet empty()}
          <p class="small muted empty">
            {annotation.filter !== 'doubt' || annotation.followReady
              ? '沒有符合條件的步驟。'
              : session.desktop
                ? '要用 TemotoAI-3 分析，才知道模型哪裡沒把握。'
                : '瀏覽器預覽沒有 Rust 核心，看不出模型哪裡沒把握。'}
          </p>
        {/snippet}
      </VirtualList>
    </div>
    {#if menu && menuStep}
      <ContextMenu
        items={menuItems}
        x={menu.x}
        y={menu.y}
        label={menuBulk ? `選取的 ${annotation.picked.length} 步的動作` : `第 ${annotation.stepRef(menuStep)} 顆的動作`}
        onSelect={selectMenu}
        onClose={() => (menu = null)}
      />
    {/if}
  {/if}

  {#if page === 'branch' && session.chart && annotation.keysReady}
    <div class="upper scroll">
      <Deferred label="載入打法分支">
        <BranchPanel />
      </Deferred>
    </div>
  {/if}

  {#if page === 'memo'}
    <section class="section stack">
      <label class="field">
        <span class="field-label">你的名字</span>
        <input class="input" value={annotation.annotator} placeholder="協作時用來區分是誰標的" onchange={(event) => annotation.setAnnotator(event.currentTarget.value)} />
        <span class="field-hint" class:help={annotation.draft.annotators.length === 0}>
          <span class="help">記在每一顆的標注上。</span>{annotation.draft.annotators.length > 0 ? `這份標注的參與者：${annotation.draft.annotators.join('、')}` : ''}
        </span>
      </label>
      <label class="field">
        <span class="field-label">整體備註</span>
        <textarea
          class="input memo"
          rows="4"
          placeholder="例如：這份是 SSS 玩家的打法、手順的整體習慣、不確定的段落…"
          value={annotation.draft.memo}
          disabled={!records.activeId}
          oninput={(event) => annotation.setOverallMemo(event.currentTarget.value)}
        ></textarea>
      </label>
    </section>
    <section class="section stack-sm">
      <div class="section-title">區段備註</div>
      {#each annotation.draft.ranges as range, index (index)}
        <div class="range">
          <button class="linkish mono small" onclick={() => seekTo(range.from)}>{formatClock(range.from)}–{formatClock(range.to)}</button>
          <span class="small grow">{range.memo}{range.by ? `（${range.by}）` : ''}</span>
          <button class="btn btn--icon" onclick={() => annotation.removeRange(index)} aria-label="刪除這段備註" title="刪除">
            <Icon name="trash" size={14} />
          </button>
        </div>
      {:else}
        <p class="small muted">還沒有區段備註。<span class="help">可以記「這段真人會交叉」「這段兩種打法都常見」之類的說明。</span></p>
      {/each}
      <div class="row">
        <input class="input mono" aria-label="開始秒數" placeholder="開始秒" bind:value={rangeFrom} />
        <input class="input mono" aria-label="結束秒數" placeholder="結束秒" bind:value={rangeTo} />
        <button class="btn" onclick={useLoopRange} title="循環開啟時取循環範圍，否則取目前時間">取目前範圍</button>
      </div>
      <input class="input" placeholder="這段的說明" bind:value={rangeMemo} onkeydown={(event) => event.key === 'Enter' && addRange()} />
      <button class="btn" disabled={!rangeValid || !records.activeId} onclick={addRange}>
        <Icon name="plus" size={14} />加入區段備註
      </button>
    </section>
    <section class="section stack-sm" aria-label="分組">
      <div class="section-title">分組</div>
      <p class="xsmall muted help">
        看譜時覺得「這幾顆是一組」就標起來：在「逐顆標注」清單選這組的第一顆{#if groupKey}按 <Keys action="annot.group" />（或右鍵「從這顆開始分組」），
        再選最後一顆按一次{:else}按右鍵「從這顆開始分組」，再選最後一顆按右鍵「分組到這顆」{/if}。之後可以在清單按右鍵把單顆移出或加入。名稱可以不填；分組會跟著標注一起匯出，用來研究人怎麼拆解譜面，目前不影響模型。
      </p>
      <p class="xsmall muted help">
        「逐顆標注」的「自動預填分組」可以先切一份草稿；標「預填」的組要確認、改名或增減 Notes 後才算你的分組。
      </p>
      {#each annotation.groupList as item (item.index)}
        {@const name = annotation.groupName(item.index)}
        <div class="range">
          <button class="linkish mono small" onclick={() => playGroup(item.index)} title="循環播放這組">
            {item.notes.length > 0
              ? `第 ${annotation.noteNumber(item.notes[0])}–${annotation.noteNumber(item.notes[item.notes.length - 1])} 顆`
              : '找不到 Note'}
          </button>
          <span class="xsmall muted" style="white-space: nowrap">{item.notes.length} 顆</span>
          {#if item.group.prefilled}<span class="badge badge--quiet">預填</span>{/if}
          <input
            class="input grow"
            aria-label={`分組「${name}」的名稱`}
            placeholder="名稱（選填）"
            value={item.group.label ?? ''}
            onchange={(event) => annotation.renameGroup(item.index, event.currentTarget.value)}
          />
          {#if item.group.prefilled}
            <button class="btn btn--icon" onclick={() => annotation.confirmGroup(item.index)} aria-label={`確認分組「${name}」`} title="確認">
              <Icon name="check" size={14} />
            </button>
          {/if}
          <button class="btn btn--icon" onclick={() => removeGroup(item.index)} aria-label={`刪除分組「${name}」`} title="刪除">
            <Icon name="trash" size={14} />
          </button>
        </div>
      {:else}
        <p class="small muted">還沒有分組。</p>
      {/each}
    </section>
  {/if}

  {#if page === 'memo'}
    <section class="section stack-sm" aria-label="一次清除">
      <div class="section-title">一次清除</div>
      <p class="xsmall muted help">只影響目前這份譜面的標注。清除後可在提示上按「復原」。</p>
      {#if confirmingClear}
        <div class="clear-confirm alert alert--warn" role="alertdialog" aria-label="確認清除">
          <p class="small">{CLEAR_TEXT[confirmingClear].ask(counts)}</p>
          <div class="row">
            <button class="btn btn--danger" onclick={() => confirmingClear && runClear(confirmingClear)}>
              <Icon name="trash" size={14} />清除
            </button>
            <button class="btn" onclick={() => (confirmingClear = null)}>
              <Icon name="x" size={14} />取消
            </button>
          </div>
        </div>
      {:else}
        <div class="row row-wrap">
          <button class="btn" disabled={!records.activeId || counts.hands === 0} onclick={() => askClear('hands')}>
            {CLEAR_TEXT.hands.button}
          </button>
          <button class="btn" disabled={!records.activeId || counts.memos === 0} onclick={() => askClear('memos')}>
            {CLEAR_TEXT.memos.button}
          </button>
          <button class="btn" disabled={!records.activeId || counts.hands + counts.memos === 0} onclick={() => askClear('all')}>
            {CLEAR_TEXT.all.button}
          </button>
        </div>
      {/if}
    </section>
  {/if}

  {#if page === 'share'}
    <section class="section stack-sm">
      <div class="section-title">分享這份標注</div>
      <p class="small muted help">標注連同原譜一起轉成標注檔（maimotion-hand-annotation），每顆 Note 一行。複製後可以直接貼給其他人，對方匯入就能合併。</p>
      <div class="row row-wrap">
        <button class="btn btn--primary" disabled={!annotation.keysReady || !session.chart} onclick={copyAll}>
          <Icon name="copy" size={14} />複製標注
        </button>
        <button class="btn" disabled={!annotation.keysReady || !session.chart} onclick={download}>
          <Icon name="download" size={14} />匯出檔案
        </button>
      </div>
    </section>
    <section class="section stack-sm">
      <div class="section-title">匯入別人的標注</div>
      <textarea class="textarea" rows="5" placeholder="貼上標注檔內容" bind:value={importText}></textarea>
      <div class="row row-wrap">
        <button class="btn" onclick={() => fileInput?.click()}>
          <Icon name="upload" size={14} />開啟檔案
        </button>
        <input class="sr-only" type="file" accept=".json,application/json" bind:this={fileInput} onchange={pickFile} tabindex="-1" />
      </div>
      <fieldset class="modes">
        <legend class="field-label">同一顆 Note 手順不同時</legend>
        <label class="check">
          <input type="radio" name="import-mode" value="fill" bind:group={importMode} />
          <span>保留我的，只補我還沒標的</span>
        </label>
        <label class="check">
          <input type="radio" name="import-mode" value="replace" bind:group={importMode} />
          <span>改用匯入的</span>
        </label>
      </fieldset>
      <button class="btn" disabled={importText.trim() === '' || importing} onclick={runImport}>
        <Icon name="upload" size={14} />匯入並合併
      </button>
      {#if importMessage}
        <div class="alert" class:alert--error={importMessage.tone === 'error'} role="status">{importMessage.text}</div>
      {/if}
      <p class="xsmall muted help">匯入時以原譜比對：已有同一份譜面的紀錄就合併進去，沒有就連同原譜新增一筆紀錄。備註與區段備註兩邊都會保留。</p>
    </section>
  {/if}

  {#if page === 'compare'}
    <section class="section stack-sm">
      <div class="section-title">和模型比對</div>
      <p class="small muted help">選一個模型，其餘照「參數」分頁的設定，分別求出模型最佳解與「照你的標注打」的最佳解。只用已確認的步驟：「確定」比手是否相同，「皆可」兩隻手都算吻合，「不確定」不列入（Slide 的起點與滑行分開看）。</p>
      {#if hasBranches}
        <p class="small help">有打法分支時，每一段的各種打法都會和模型比，每段挑一種，結果採用整首吻合率最高的組合。</p>
      {/if}
      <div class="compare-row" bind:this={compareRow}>
        <ModelPicker value={scoring} anchor={compareRow} rate={(choice) => annotation.agreementFor(choice)} onChange={switchModel} />
        <button
          class="btn btn--primary"
          disabled={!session.desktop || annotation.evaluating || session.loading || stats.done === 0}
          onclick={() => void annotation.evaluate()}
        >
          <Icon name={annotation.evaluating ? 'loader' : 'compare'} size={14} spin={annotation.evaluating} />
          {annotation.evaluating ? '比對中…' : evaluation ? '重新比對' : '開始比對'}
        </button>
      </div>
      <p class="xsmall muted compare-status" role="status">{compareStatus}</p>
      <p class="xsmall muted help">換模型時盤面跟著換；比對過的結果會暫存，換回來先顯示，改了參數就要重新比對。</p>
      {#if !session.desktop}
        <p class="xsmall muted">瀏覽器預覽沒有 Rust 核心，比對只能在桌面版執行。</p>
      {:else if stats.done === 0}
        <p class="xsmall muted">還沒有確認過的標注。</p>
      {/if}
      {#if annotation.evaluationError}
        <div class="alert alert--error" role="alert">{annotation.evaluationError}</div>
      {/if}
    </section>

    {#if evaluation}
      <section class="section stack-sm" aria-label="比對結果">
        <dl class="kv">
          {#if routeScores.length > 1}
            <dt>採用的打法</dt>
            <dd class="route-pick">
              <span>{chosenName}</span>
              {#if canSwitchToChosen}
                <button class="linkish" onclick={() => annotation.usePicks(chosenPicks)}>{chosenIds.length > 1 ? '切到這組' : '切到這條'}</button>
              {/if}
            </dd>
          {/if}
          <dt>參與比對</dt>
          <dd>{evaluation.matched} 顆{evaluation.unmatchedKeys.length > 0 ? `（${evaluation.unmatchedKeys.length} 顆對不上 Note）` : ''}</dd>
          <dt>吻合</dt>
          <dd>{agreement === null ? '—' : `${evaluation.agreed}／${evaluation.compared}（${agreement}%）`}</dd>
          <dt>模型分數</dt>
          <dd>{evaluation.model ? evaluation.model.cost.toFixed(3) : '—'}</dd>
          <dt>照標注</dt>
          <dd>
            {#if evaluation.human}
              {evaluation.human.cost.toFixed(3)}{skipped.length > 0 ? `（略過 ${skipped.length} 處）` : ''}
            {:else}
              做不到
            {/if}
          </dd>
          {#if gap !== null}
            <dt>差距</dt>
            <dd>{gap >= 0 ? '+' : ''}{gap.toFixed(3)}</dd>
          {/if}
        </dl>
        <p class="xsmall muted help">分數越低越好。差距越小，代表目前參數越認同真人的打法；若照標注反而更低，是搜尋沒找到真人打法。</p>
        {#if modelSkipped.length > 0}
          <div class="alert alert--warn" role="status">
            <div class="alert-title">{COMPARE_ALERT_TITLE.modelSkipped(modelSkipped.length)}</div>
            <p class="help">模型本身做不到的 Notes 先略過，照標注求解時也一起略過，兩邊才是同一份譜面；那幾顆的標記不列入吻合，位置列在下方。</p>
          </div>
        {/if}
        {#if skipped.length > 0 && evaluation.humanSolution}
          <div class="alert alert--warn" role="status">
            <div class="alert-title">{COMPARE_ALERT_TITLE.skipped(skipped.length)}</div>
            <p class="help">那幾顆的標記先擱著、照模型的手接下去，後面的標注照常求解，位置列在下方。照標注的分數因此只供參考。</p>
          </div>
        {/if}
        {#if infeasible}
          <div class="alert alert--warn" role="status">
            <div class="alert-title">{COMPARE_ALERT_TITLE.infeasible}</div>
            <p>{infeasible.message}</p>
            {#if infeasible.timeSeconds !== null}
              <button class="linkish mono" onclick={() => seekTo(infeasible.timeSeconds ?? 0, infeasible.noteIds[0])}>
                {formatClock(infeasible.timeSeconds)}（{infeasible.noteIds.join('、')}）
              </button>
            {/if}
          </div>
        {/if}
        {#if evaluation.humanSolution || compareAlerts.length > 0}
          <div class="row row-wrap">
            {#if evaluation.humanSolution}
              <button class="btn" onclick={toggleHumanView} aria-pressed={showingHuman}>
                <Icon name="eye" size={14} />{showingHuman ? '回到模型方案' : '在盤面看照標注的打法'}
              </button>
            {/if}
            {#if compareAlerts.length > 0}
              <CopyDebugButton
                report={compareReport}
                iconSize={14}
                title="包含版本、比對結果、參數與完整標注檔，可直接貼給開發者"
              />
            {/if}
          </div>
        {/if}
        {#if compareAlerts.length > 0}
          <p class="xsmall muted help">確認沒有標錯之後，按「複製除錯資訊」，把整段貼給開發者就好。</p>
        {/if}
      </section>
      {#if routeScores.length > 1}
        <section class="section stack-sm">
          <div class="section-title">各種打法的吻合</div>
          <dl class="kv route-scores">
            {#each routeScores as item (item.id)}
              {@const rate = agreementRate(item.agreed, item.compared)}
              <dt class="route-name">
                <span class="route-dot" style={`background:${annotation.optionColor(item.id)}`}></span>
                <span class="route-label">{annotation.optionName(item.id, item.name)}</span>
                {#if item.id === MAIN_LINE ? chosenIds.length === 0 : chosenIds.includes(item.id)}<span class="badge">採用</span>{/if}
              </dt>
              <dd>{rate === null ? '—' : `${item.agreed}／${item.compared}（${rate}%）`}</dd>
            {/each}
          </dl>
          <p class="xsmall muted help">
            每一列是只把那一段換成這種打法、其他照主線的吻合。每段挑一種，採用整首吻合率最高的組合；同樣吻合率時取比對步數多的，再一樣就取主線或排在前面的打法。
          </p>
        </section>
      {/if}
      {#if skipped.length > 0}
        <section class="section stack-sm">
          <div class="section-title">照標注略過的地方（{skipped.length}）</div>
          <div class="divergences">
            {#each skipped as item, index (index)}
              {@const info = skippedNotes(item.noteIds)}
              <button class="item" title={info.what} onclick={() => seekTo(item.timeSeconds ?? 0, item.noteIds[0])}>
                <span class="mono xsmall muted time">{formatClock(item.timeSeconds ?? 0)}</span>
                <span class="what small">{info.what}</span>
                <span class="hands small mono">標記 {info.hands || '—'}</span>
              </button>
            {/each}
          </div>
        </section>
      {/if}
      {#if modelSkipped.length > 0}
        <section class="section stack-sm">
          <div class="section-title">模型略過的地方（{modelSkipped.length}）</div>
          <div class="divergences">
            {#each modelSkipped as item, index (index)}
              {@const info = skippedNotes(item.noteIds)}
              {@const what = modelSkippedText(item)}
              <button class="item" title={what} onclick={() => seekTo(item.timeSeconds ?? 0, item.noteIds[0])}>
                <span class="mono xsmall muted time">{formatClock(item.timeSeconds ?? 0)}</span>
                <span class="what small">{what}</span>
                <span class="hands small mono">標記 {info.hands || '—'}</span>
              </button>
            {/each}
          </div>
        </section>
      {/if}
      {#if evaluation.divergences.length > 0}
        <section class="section stack-sm">
          <div class="section-title">與模型不同（{evaluation.divergences.length}）</div>
          <div class="divergences">
            {#each evaluation.divergences as item (item.noteId + item.part)}
              <button class="item" onclick={() => seekTo(item.timeSeconds, item.noteId)}>
                <span class="mono xsmall muted time">{formatClock(item.timeSeconds)}</span>
                <span class="what small">{session.noteById.get(item.noteId) ? describe(session.noteById.get(item.noteId)!) : item.key}{item.part === 'track' ? '（滑行）' : ''}</span>
                <span class="hands small mono">真人 {handText(item.human)}・模型 {handText(item.model)}</span>
              </button>
            {/each}
          </div>
        </section>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .annotate {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .head {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--c-border);
  }

  .title {
    font-size: var(--fs-md);
  }

  /* 第二層分頁：沒有凹槽、選中項是淡色的滑動膠囊，和第一層的反白分段控制一眼分得出層級。 */
  .views {
    margin-top: var(--space-1);
  }

  .view {
    padding: 0 var(--space-1);
  }

  .editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .note-title {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    align-items: center;
    min-width: 0;
    line-height: var(--lh-tight);
  }

  .line {
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr);
    align-items: start;
    gap: var(--space-2);
  }

  .line-label {
    padding: 6px 0 0;
    background: none;
    border: none;
    font-size: var(--fs-sm);
    color: var(--c-text-dim);
    text-align: left;
    cursor: pointer;
  }

  .line-label:disabled {
    cursor: default;
  }

  /* 目前這一步：A／D 會標到這一行。用淺底色標出，不用左側色條。 */
  .line.is-active {
    margin: 0 calc(-1 * var(--space-2));
    padding: var(--space-1) var(--space-2);
    background: var(--c-control);
    border-radius: var(--radius-item);
  }

  .line.is-active .line-label {
    color: var(--c-text-strong);
    font-weight: 600;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .choice {
    min-width: 56px;
  }

  /* 左右手選中時沿用左右手的顏色，另有文字 L／R 區分，不只靠顏色。 */
  .choice.left[aria-pressed='true'],
  .choice.left[aria-pressed='true']:hover:not(:disabled) {
    background: var(--c-left);
    color: var(--c-on-hand);
  }

  .choice.right[aria-pressed='true'],
  .choice.right[aria-pressed='true']:hover:not(:disabled) {
    background: var(--c-right);
    color: var(--c-on-hand);
  }

  .grow {
    flex: 1 1 auto;
    min-width: 0;
  }

  .memo {
    resize: vertical;
    min-height: 0;
    font-family: var(--font-sans);
  }

  .keys {
    line-height: 1.9;
  }

  .tools {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .list-head {
    --swap-ease: cubic-bezier(0.3, 0.7, 0.2, 1);
    display: grid;
    min-height: 49px;
    padding: var(--space-2) var(--space-4);
    overflow: hidden;
    border-bottom: 1px solid var(--c-border);
  }

  /* 兩層疊在同一格：關上的那層淡出並略為位移（篩選列往上、工具列往下），曲線與時長同左側譜面紀錄。 */
  .head-layer {
    grid-area: 1 / 1;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    transition:
      opacity 180ms ease 60ms,
      transform 260ms var(--swap-ease);
  }

  .head-layer.is-shut {
    opacity: 0;
    pointer-events: none;
    transition:
      opacity 120ms ease,
      transform 260ms var(--swap-ease);
  }

  .head-filter.is-shut {
    transform: translateY(-10px);
  }

  .head-bar.is-shut {
    transform: translateY(8px);
  }

  @media (prefers-reduced-motion: reduce) {
    .head-layer,
    .head-layer.is-shut {
      transition: none;
    }
  }

  /* 選取工具列：和左側譜面紀錄的選取列同一款膠囊，取代篩選列。 */
  .selection {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    height: 32px;
    padding: 0 var(--space-1) 0 14px;
    background: var(--c-control);
    border-radius: var(--radius-pill);
  }

  .selection-count {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .selection .btn--icon {
    flex: none;
    min-height: 26px;
    min-width: 26px;
    padding: 0;
    background: none;
    border-color: transparent;
  }

  .selection .btn--icon:hover:not(:disabled),
  .selection .btn--icon.is-open {
    background: var(--c-control-hover);
  }

  /* 分組、分支：工具列上常用的兩個動作，圖示加文字；其他批次動作收在「⋯」。 */
  .selection .pick-action {
    flex: none;
    gap: var(--space-1);
    min-height: 26px;
    padding: 0 10px 0 8px;
  }

  /* 上方編輯區吃剩下的高度，內容多時自己捲動。 */
  .upper {
    flex: 1 1 auto;
    min-height: 0;
  }

  /* 清單固定高度貼在底部：選到哪顆音符都不會讓清單上緣移動。 */
  .lower {
    position: relative;
    display: flex;
    flex: 0 0 auto;
    flex-direction: column;
    min-height: 0;
    border-top: 1px solid var(--c-border);
  }

  .lower :global(.list) {
    flex: 1 1 auto;
    min-height: 0;
  }

  .route {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding-bottom: var(--space-2);
    border-bottom: 1px solid var(--c-border);
  }

  .split-note {
    flex-basis: 100%;
  }

  .mark-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--c-border);
    background: var(--c-control);
  }

  /* 標記中的新分支範圍：淺底色標出，不用色條。 */
  .item.is-pending {
    background: var(--c-control);
  }

  .item :global(.lanes) {
    left: var(--space-4);
  }

  /* 位置與固定列高由 VirtualList 給（見 ROW_HEIGHT）。 */
  .item {
    overflow: hidden;
    display: grid;
    grid-template-columns: minmax(20px, auto) 60px minmax(0, 1fr) auto;
    grid-template-areas:
      'num time what hands'
      'num time flags flags';
    align-items: center;
    column-gap: var(--space-2);
    width: 100%;
    padding: var(--space-1) var(--space-4);
    background: none;
    border: none;
    border-bottom: 1px solid var(--c-border);
    text-align: left;
    cursor: pointer;
  }

  .item:hover {
    background: var(--c-control);
  }

  .item.is-current .time {
    color: var(--c-accent);
  }

  .item.is-selected {
    background: var(--c-control-hover);
  }

  /* 多選中的步驟：比照左側譜面紀錄，淺底加一圈主色細框（整圈，不是左側色條）。 */
  .item.is-picked {
    background: var(--c-control-hover);
    box-shadow: inset 0 0 0 1px var(--c-primary);
  }

  .item.is-picked .num {
    color: var(--c-primary);
  }

  /* ---- 分組軸：同一組的列在左側連成一條線，頭尾留一點空隙並收圓角 ---- */

  .group-bar {
    position: absolute;
    top: 4px;
    bottom: 4px;
    width: 3px;
    background: var(--c-accent);
    border-radius: 2px;
    pointer-events: none;
  }

  .group-bar.is-alt {
    background: color-mix(in srgb, var(--c-accent) 45%, var(--c-text-dim));
  }

  /* 預填（還沒確認）的分組：同色虛線，不另加顏色。 */
  .group-bar.is-prefilled {
    width: 0;
    background: none;
    border-left: 3px dashed var(--c-accent);
    border-radius: 0;
  }

  .group-bar.is-prefilled.is-alt {
    border-left-color: color-mix(in srgb, var(--c-accent) 45%, var(--c-text-dim));
  }

  .group-bar.joins-up {
    top: -1px;
    border-top-left-radius: 0;
    border-top-right-radius: 0;
  }

  .group-bar.joins-down {
    bottom: 0;
    border-bottom-left-radius: 0;
    border-bottom-right-radius: 0;
  }

  /* 標分組時的提示：浮在清單標題列上方。 */
  .group-hint {
    position: absolute;
    right: var(--space-4);
    bottom: calc(100% + var(--space-2));
    left: var(--space-4);
    z-index: 5;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-1) var(--space-1) var(--space-3);
    background: var(--c-panel);
    border: 1px solid var(--c-border);
    border-radius: var(--radius-pill);
    box-shadow: var(--shadow-pop);
  }

  .group-label {
    color: var(--c-accent);
  }

  .num {
    grid-area: num;
    text-align: right;
  }

  .time {
    grid-area: time;
  }

  .what {
    grid-area: what;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hands {
    grid-area: hands;
    white-space: nowrap;
  }

  /* 預填以虛線外框表示，與確認過的實心文字區分。 */
  .hands.is-prefilled {
    padding: 0 6px;
    border: 1px dashed var(--c-border-strong);
    border-radius: var(--radius-pill);
    color: var(--c-text-dim);
  }

  .hands.is-empty {
    color: var(--c-text-dim);
  }

  .flags {
    grid-area: flags;
    display: flex;
    flex-wrap: nowrap;
    overflow: hidden;
    gap: var(--space-1);
  }

  .flags:empty {
    display: none;
  }

  .empty {
    padding: var(--space-4);
  }

  .range {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .range .linkish {
    flex: none;
    white-space: nowrap;
  }

  .modes {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    padding: 0;
    border: none;
  }

  .divergences {
    margin: 0 calc(-1 * var(--space-4));
  }

  /* 比對：模型選單＋比對鈕同一列；選單打開時和這一列同寬。 */
  .compare-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .compare-status:empty {
    display: none;
  }

  /* 比對結果的打法：名稱用一般字，數字才用等寬。 */
  .route-pick {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    font-family: inherit;
  }

  /* 名稱太長時省略，吻合數字靠右一欄不被擠掉。 */
  .route-scores {
    grid-template-columns: minmax(0, 1fr) max-content;
  }

  .route-name {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
  }

  .route-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }

  .route-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
