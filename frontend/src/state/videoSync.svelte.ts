// 主視窗這一端的影片同步：把譜面狀態、選到的音符與播放狀態送給影片視窗，
// 接收影片視窗的影片連結、跟隨時間與標註快捷鍵。

import { isDesktop } from '../lib/api';
import { searchLevel } from '../lib/labelTask';
import { stepLabel } from '../lib/notes';
import {
  openChannel,
  searchQuery,
  videoApi,
  type ChartState,
  type HandcamNoteData,
  type ToMain,
  type ToVideo,
} from '../lib/video';
import { annotation } from './annotation.svelte';
import { labelTask } from './labelTask.svelte';
import { playback } from './playback.svelte';
import { maidataField, recordTitle, records, WIKI_TYPE_LABEL, wikiDifficultyLabel } from './records.svelte';
import { session } from './session.svelte';

const MAIDATA_DIFFICULTIES = ['EASY', 'BASIC', 'ADVANCED', 'EXPERT', 'MASTER', 'Re:MASTER', 'ORIGINAL'];
/** 選到音符之後這段時間內，播放時間的變動視為選取造成，不另外通知影片。 */
const CUE_QUIET_MS = 400;
/** 主視窗播放時，定期讓影片校正時間。 */
const RESYNC_MS = 1000;
/** 播放中時間和預期的差超過這個值，視為使用者跳轉（點時間軸、循環跳回），立刻通知影片。 */
const JUMP_SECONDS = 0.15;

/** 搜尋用的曲名與難度。 */
function queryFor(): string {
  const record = records.active;
  if (!record) return '';
  const task = labelTask.current;
  if (task) return searchQuery(task.item.title, searchLevel(task.item));
  const origin = record.wiki ?? record.adx;
  if (origin) {
    const type = origin.chartType === 'deluxe' ? 'でらっくす譜面' : WIKI_TYPE_LABEL[origin.chartType];
    return searchQuery(`${origin.title} ${type}`, wikiDifficultyLabel(origin.difficulty));
  }
  const title = record.majdata?.title || maidataField(record.source, 'title') || recordTitle(record);
  // 解析時取難度最高的 &inote_N。
  let level = -1;
  for (let index = 7; index >= 1; index -= 1) {
    if (new RegExp(`^&inote_${index}=`, 'm').test(record.source)) {
      level = index - 1;
      break;
    }
  }
  return searchQuery(title, MAIDATA_DIFFICULTIES[level] ?? '');
}

class VideoSync {
  #channel: ReturnType<typeof openChannel<ToMain>> | null = null;
  /** 影片視窗最後一次送來的跟隨時間；主視窗因此 seek 時不回送。 */
  #followed = Number.NaN;
  #cueAt = 0;
  #lastSentTime = Number.NaN;
  #resync: ReturnType<typeof setInterval> | undefined;
  /** 影片視窗要求的暫停不再通知回去（影片已經自己停在正確位置）。 */
  #silentPause = false;
  #lastPlaying: boolean | null = null;
  #lastRate = Number.NaN;
  /** 播放中上一次的時間與當時的 performance.now()，用來偵測跳轉。 */
  #lastPlayTime = Number.NaN;
  #lastPlayWall = 0;

  /** 目前要給影片視窗的譜面狀態。 */
  get chartState(): ChartState {
    const record = records.active;
    const notes = annotation.ordered;
    const step = annotation.currentStep;
    const stats = annotation.stats;
    return {
      recordId: record?.id ?? null,
      title: record ? recordTitle(record) : '',
      query: queryFor(),
      ready: !!record && !!session.chart && annotation.keysReady && annotation.recordId === record.id,
      firstTime: notes[0]?.timeSeconds ?? null,
      lastTime: notes.at(-1)?.timeSeconds ?? null,
      range: playback.hasRange ? { start: playback.startSeconds, end: playback.endSeconds } : null,
      selected: step
        ? { id: step.note.id, time: step.time, label: stepLabel(step, session.pathById) }
        : null,
      link: annotation.draft.video ?? null,
      done: stats.done,
      total: stats.total,
    };
  }

  /** App 掛載時呼叫；回傳清理函式。 */
  start(): () => void {
    this.#channel = openChannel<ToMain>('main', (message) => this.#handle(message));
    return () => {
      this.#channel?.close();
      this.#channel = null;
      clearInterval(this.#resync);
    };
  }

  send(message: ToVideo): void {
    this.#channel?.send(message);
  }

  sendState(): void {
    this.send({ type: 'state', state: $state.snapshot(this.chartState) as ChartState });
  }

  /** 開啟（或切到）影片視窗。 */
  async open(): Promise<void> {
    if (isDesktop()) {
      await videoApi.openWindow();
      return;
    }
    const url = new URL(window.location.href);
    url.search = '?view=video';
    url.hash = '';
    window.open(url.toString(), 'maimotion-video', 'popup,width=1120,height=720');
  }

  /** 選到新的音符：影片跳到它。 */
  cue(noteId: string, time: number): void {
    this.#cueAt = performance.now();
    this.send({ type: 'cue', time, noteId });
  }

  /** 主視窗開始或停止播放、改變倍率。 */
  playbackChanged(playing: boolean, rate: number): void {
    const rateChanged = rate !== this.#lastRate;
    const playingChanged = playing !== this.#lastPlaying;
    this.#lastRate = rate;
    this.#lastPlaying = playing;
    if (rateChanged) this.send({ type: 'rate', rate });
    // 暫停中只改倍率：不送播放狀態，免得把影片拉回主視窗的時間。
    if (!playingChanged && !playing) return;
    clearInterval(this.#resync);
    if (this.#silentPause && !playing) {
      this.#silentPause = false;
      return;
    }
    this.#silentPause = false;
    this.#sendPlayback(playing, playback.time, rate);
    if (playing) {
      this.#resync = setInterval(() => {
        if (playback.playing) this.#sendPlayback(true, playback.time, playback.rate);
      }, RESYNC_MS);
    }
  }

  #sendPlayback(playing: boolean, time: number, rate: number): void {
    this.send({ type: 'playback', playing, time, rate, at: Date.now() });
  }

  /** 主視窗暫停時拖曳時間軸：影片跟著移動。跟隨影片或選取音符造成的變動不回送。 */
  timeChanged(time: number): void {
    if (playback.playing) {
      const now = performance.now();
      const expected = this.#lastPlayTime + ((now - this.#lastPlayWall) / 1000) * playback.rate;
      if (Math.abs(time - expected) > JUMP_SECONDS) this.#sendPlayback(true, time, playback.rate);
      this.#lastPlayTime = time;
      this.#lastPlayWall = now;
      // 播放過後，暫停時再跳回同一個時間也要通知影片。
      this.#lastSentTime = Number.NaN;
      return;
    }
    this.#lastPlayTime = Number.NaN;
    if (Math.abs(time - this.#followed) < 1e-4) return;
    if (performance.now() - this.#cueAt < CUE_QUIET_MS) return;
    if (Math.abs(time - this.#lastSentTime) < 1e-4) return;
    this.#lastSentTime = time;
    this.#sendPlayback(false, time, playback.rate);
  }

  #pauseQuietly(): void {
    if (!playback.playing) return;
    this.#silentPause = true;
    playback.pause();
  }

  #handle(message: ToMain): void {
    switch (message.type) {
      case 'hello':
        this.sendState();
        this.send({ type: 'rate', rate: playback.rate });
        break;
      case 'link':
        annotation.setVideo(message.link);
        break;
      case 'follow':
        // 影片視窗接手（例如播放中選到音符開始播片段）：主視窗停下改跟影片。
        if (playback.playing) this.#pauseQuietly();
        playback.seek(message.time);
        // 超出譜面範圍時 seek 會夾住；記夾過的值，才不會又回送給影片。
        this.#followed = playback.time;
        break;
      case 'transport':
        if (message.action === 'pause') this.#pauseQuietly();
        playback.seek(message.time);
        this.#followed = playback.time;
        if (message.action === 'play') playback.play();
        break;
      case 'rate':
        playback.setRate(message.rate);
        break;
      case 'shortcut':
        annotation.handleShortcut(message.action);
        break;
      case 'step':
        annotation.step(message.direction);
        break;
      case 'handcam-request':
        this.send({ type: 'handcam-notes', recordId: records.active?.id ?? null, notes: this.#handcamNotes() });
        break;
      case 'handcam-apply': {
        const same = message.recordId !== null && message.recordId === records.active?.id && annotation.recordId === message.recordId;
        const count = same ? annotation.prefillFromVideo(message.marks) : null;
        this.send({ type: 'handcam-applied', count });
        break;
      }
    }
  }

  /** 手元影片預填用的音符：有定位鍵的全部音符，Slide 附上路徑。 */
  #handcamNotes(): HandcamNoteData[] {
    if (!annotation.keysReady) return [];
    return annotation.ordered
      .filter((note) => !!note.key)
      .map((note) => {
        const path = note.pathId ? session.pathById.get(note.pathId) : undefined;
        return {
          key: note.key!,
          kind: note.kind,
          button: note.button,
          touchArea: note.touchArea,
          position: { x: note.position.x, y: note.position.y },
          time: note.timeSeconds,
          hasHead: note.hasHead,
          motionStart: note.motionStart,
          motionEnd: note.motionEnd,
          path: path ? path.samples.map((sample) => ({ u: sample.u, x: sample.x, y: sample.y })) : null,
          branches: path ? path.branches.map((line) => line.map((sample) => ({ u: sample.u, x: sample.x, y: sample.y }))) : [],
        };
      });
  }
}

export const videoSync = new VideoSync();
