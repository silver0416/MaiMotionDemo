// 預填是模型填的、還是從影片推測的（NoteAnnotation.prefilledFrom）。執行：npm run test:web
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { describe, it } from 'node:test';
import type { HandAnnotation, Note, NoteAnnotation } from '../src/lib/types.ts';

// annotation.ts 和它用到的檔案照 Vite 的寫法引用（不帶副檔名），在 Node 裡直接跑時補上 .ts。
registerHooks({
  resolve: (specifier, context, next) =>
    next(/^\.{1,2}\/[^.]+$/.test(specifier) ? `${specifier}.ts` : specifier, context),
});
const { cleanMark, composeMark, emptyDraft, humanMark, isModelDraft, isPrefilledPart, merge, setPrefilled } = await import(
  '../src/lib/annotation.ts'
);

const slide = { id: 'n0', key: 'k', kind: 'slide', hasHead: true } as unknown as Note;

function video(mark: Partial<NoteAnnotation>): NoteAnnotation {
  return { key: 'k', prefilled: true, prefilledFrom: 'video', ...mark };
}

describe('影片推測的預填', () => {
  it('仍是預填，但不算模型預填', () => {
    assert.equal(isPrefilledPart(video({ hand: 'L' }), 'hand'), true);
    assert.equal(isModelDraft(video({ hand: 'L' }), 'hand'), false);
    assert.equal(isModelDraft({ key: 'k', hand: 'L', prefilled: true }, 'hand'), true);
    // 真人標的、還沒有手的步驟都不是預填。
    assert.equal(isModelDraft({ key: 'k', hand: 'L' }, 'hand'), false);
    assert.equal(isModelDraft({ key: 'k', hand: 'L', prefilled: true }, 'track'), false);
  });

  it('還有一步沒確認時留著來源，全部確認後拿掉', () => {
    const mark = video({ hand: 'L', track: 'R' });
    setPrefilled(mark, { hand: false, track: true });
    assert.deepEqual(mark, { key: 'k', hand: 'L', track: 'R', prefilled: true, prefilledPart: 'track', prefilledFrom: 'video' });
    setPrefilled(mark, { hand: false, track: false });
    assert.deepEqual(mark, { key: 'k', hand: 'L', track: 'R' });
  });

  it('存檔讀回來時保留，不是預填或不認得的來源就略過', () => {
    assert.deepEqual(cleanMark(video({ hand: 'L' })), video({ hand: 'L' }));
    assert.deepEqual(cleanMark({ key: 'k', hand: 'L', prefilledFrom: 'video' }), { key: 'k', hand: 'L' });
    assert.deepEqual(cleanMark({ ...video({ hand: 'L' }), prefilledFrom: 'other' }), { key: 'k', hand: 'L', prefilled: true });
  });

  it('只留真人資料時一起拿掉', () => {
    assert.equal(humanMark(video({ hand: 'L' })), undefined);
    assert.deepEqual(humanMark(video({ hand: 'L', track: 'R', prefilledPart: 'track' })), { key: 'k', hand: 'L' });
  });

  it('起點和滑行分屬兩條線時，來源跟著各自那一步', () => {
    const human: NoteAnnotation = { key: 'k', hand: 'L', track: 'L' };
    const join = (hand: NoteAnnotation, track: NoteAnnotation) => composeMark(slide, (part) => (part === 'hand' ? hand : track));
    assert.equal(join(human, video({ hand: 'R', track: 'R' }))?.prefilledFrom, 'video');
    // 取用的那一步已經是真人標的，另一步的影片預填沒有被取用。
    assert.equal(join(human, video({ hand: 'R', track: 'R', prefilledPart: 'hand' }))?.prefilledFrom, undefined);
    assert.equal(join(human, { key: 'k', track: 'R', prefilled: true })?.prefilledFrom, undefined);
  });

  it('合併標註檔時，補進來的影片預填仍記得來源', () => {
    const mine = { ...emptyDraft(''), notes: { k: { key: 'k', hand: 'L' } as NoteAnnotation } };
    const file = { annotators: [], memo: '', ranges: [], notes: [video({ hand: 'R', track: 'R' })] } as unknown as HandAnnotation;
    const { draft } = merge(mine, file, 'fill');
    assert.deepEqual(draft.notes.k, { key: 'k', hand: 'L', track: 'R', prefilled: true, prefilledPart: 'track', prefilledFrom: 'video' });
  });
});
