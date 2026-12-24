import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  DEFAULT_DRAFT,
  MAIN_LINEUP,
  MAIN_MODELS,
  MORE_MODELS,
  TEMOTO_MODELS,
  promoteMainCards,
  scoringOf,
  withScoring,
  type ScoringChoice,
} from '../src/lib/contract.ts';

/** 存檔版號是 `from`、選的是 `choice` 的人，更新後選到什麼。 */
const after = (from: number, choice: ScoringChoice) =>
  scoringOf(promoteMainCards(withScoring(DEFAULT_DRAFT, choice), from)).id;

describe('評分方式的主卡', () => {
  it('預設就是唯一的主卡', () => {
    assert.deepEqual(MAIN_MODELS.map((model) => model.id), [DEFAULT_DRAFT.mlModel]);
    assert.equal(DEFAULT_DRAFT.v3Variant, null);
    assert.equal(new Set(TEMOTO_MODELS.map((model) => model.id)).size, TEMOTO_MODELS.length);
  });

  it('上一代的主卡換成這一代的，收在更多模型裡', () => {
    assert.equal(after(4, { kind: 'ml', id: 'temoto-2-asagi' }), 'temoto-3-moegi');
    assert.equal(MORE_MODELS[0].id, 'temoto-2-asagi');
  });

  it('隔好幾代的一代一代換上來', () => {
    assert.equal(after(1, { kind: 'base', id: 'v4' }), 'temoto-3-moegi');
    assert.equal(after(3, { kind: 'ml', id: 'temoto-2-yamabuki' }), 'temoto-3-moegi');
    assert.equal(after(3, { kind: 'base', id: 'v4.3' }), 'temoto-3-moegi');
  });

  it('主動從更多模型選的不動，這一代選的也不動', () => {
    assert.equal(after(4, { kind: 'base', id: 'v4.3' }), 'v4.3');
    assert.equal(after(4, { kind: 'ml', id: 'temoto-2-entan' }), 'temoto-2-entan');
    assert.equal(after(1, { kind: 'ml', id: 'temoto-1-konruri' }), 'temoto-1-konruri');
    assert.equal(after(MAIN_LINEUP, { kind: 'ml', id: 'temoto-2-asagi' }), 'temoto-2-asagi');
  });
});
