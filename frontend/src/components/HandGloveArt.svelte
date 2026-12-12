<script lang="ts">
  /**
   * 手部樣式通知上方的示意圖（2026-12-12 使用者要求）：一雙白手套，和盤面上的手掌樣式同一個輪廓（lib/glove.ts）。
   * 和雲端同步的示意圖一樣直接畫在通知的底色上，不墊黑底；手套底下的深色邊在淺色配色裡就是它的輪廓線。
   * 袖口跟著配色用左右手的顏色。
   *
   * 動畫：通知出現時右手揮一揮（以手腕為中心左右擺幾下，慢慢停回原位），只播一次；游標移上去再播一次，不循環。
   * 系統設成減少動態效果時不播。
   */
  import { onMount } from 'svelte';
  import { GLOVE_BODY, GLOVE_CUFF } from '../lib/glove';
  import { reducedMotion } from '../lib/press';

  /** 手套在示意圖裡的大小（輪廓全高是 1）。 */
  const SIZE = 64;
  /** 兩手平常的內八角度（度）。 */
  const TOE_IN = 12;
  /** 手套墊邊的寬度（viewBox 單位），換回輪廓的座標。 */
  const EDGE = 3 / SIZE;
  /** 揮手的支點：袖口中間（手腕），輪廓的座標。 */
  const WRIST_Y = GLOVE_CUFF.y + GLOVE_CUFF.height / 2;

  /** 通知滑進來之後等多久才開始揮（秒）。 */
  const WAIT = 0.3;
  /** 揮手的長度（秒）、來回幾次、最大擺幅（度）。 */
  const WAVE = 1.5;
  const SWINGS = 3;
  const AMPLITUDE = 22;

  /** 右手目前多轉的角度（度）；沒在揮時是 0。 */
  let wave = $state(0);
  let playing = false;
  let frame = 0;

  function play(): void {
    if (playing || reducedMotion()) return;
    playing = true;
    const start = performance.now();
    const tick = (now: number) => {
      const t = (now - start) / 1000 - WAIT;
      if (t >= WAVE) {
        wave = 0;
        playing = false;
        return;
      }
      if (t > 0) {
        const phase = t / WAVE;
        // 擺幅從 0 漸漸變大再收回來，開始與結束都剛好在原位。
        wave = AMPLITUDE * Math.sin(Math.PI * phase) * Math.sin(2 * Math.PI * SWINGS * phase);
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
  }

  onMount(() => {
    // 等通知滑進來再開始。
    const timer = setTimeout(play, 220);
    return () => {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
    };
  });
</script>

<!-- 裝飾用：下面的文字已經說明了，輔助技術不必念這張圖。 -->
<svg class="art" viewBox="0 0 200 80" aria-hidden="true" onpointerenter={play}>
  {#each [['left', 60, TOE_IN], ['right', 140, -TOE_IN]] as const as [side, x, degrees] (side)}
    <g
      class={`hand hand--${side}`}
      transform={`translate(${x} 42) rotate(${degrees}) scale(${side === 'left' ? -SIZE : SIZE} ${SIZE})`}
    >
      <g transform={side === 'right' ? `rotate(${wave.toFixed(2)} 0 ${WRIST_Y})` : undefined}>
        <path class="edge" d={GLOVE_BODY} stroke-width={EDGE} />
        <rect class="edge" {...GLOVE_CUFF} rx={GLOVE_CUFF.height / 2} stroke-width={EDGE} />
        <path class="glove" d={GLOVE_BODY} />
        <rect class="cuff" {...GLOVE_CUFF} rx={GLOVE_CUFF.height / 2} />
      </g>
    </g>
  {/each}
</svg>

<style>
  /* 手套的白與墊邊的深色和盤面一致（固定的中性色）；袖口跟著配色。 */
  .art {
    display: block;
    width: 100%;
    height: auto;
    overflow: visible;
  }

  .edge {
    fill: #0b0d11;
    stroke: #0b0d11;
    stroke-linejoin: round;
  }

  .glove {
    fill: #f6f8fc;
  }

  .hand--left .cuff {
    fill: var(--c-left);
  }

  .hand--right .cuff {
    fill: var(--c-right);
  }
</style>
