<script lang="ts">
  /**
   * 雲端同步介紹通知上方的示意圖（2026-12-10 使用者的草圖與意見）：一條 Slide 沿弧線把星星送進雲裡。
   * 星星與箭頭的形狀沿用盤面（lib/disc.ts 的箭頭帶、lib/noteShape.ts 的星星），顏色固定用遊戲色（使用者要求，
   * 不跟「照遊戲上色」與彩度設定）。深色配色是整條同時押的金黃色 Slide，淺色（studio）是整條一般的藍色 Slide
   * （使用者 2026-12-10：「全黃」「亮色模式用藍」；遊戲裡星星和箭頭一定同色，不混搭）。
   * 星星是白邊裡面填色，描邊和雲一樣是黑的。
   * 雲是 OpenMoji 的現成素材（assets/cloud/openmoji-cloud.svg，CC BY-SA 4.0，原檔不改，來源見同資料夾 SOURCES.md）。
   * 使用者不要黑底：直接畫在通知的底色上，盤面在黑底上看不到的深色外框，在這裡就成了和雲一樣的黑色描邊。
   * 座標用盤面單位（中心 0,0、半徑 1、y 向下），照盤面的換算畫到 viewBox。
   *
   * 動畫只在通知出現時播一次（等一下、滑進雲裡、雲彈一下、回到起始畫面），游標移上去再播一次；不循環。
   * 系統設成減少動態效果時只顯示起始畫面。
   */
  import { onMount } from 'svelte';
  import cloudUrl from '../assets/cloud/openmoji-cloud.svg';
  import {
    DEFAULT_CALIBRATION as calibration,
    chevronStrip,
    directionOnSamples,
    firstRemaining,
    pointOnSamples,
    radiusPx,
    toStage,
  } from '../lib/disc';
  import { GAME_COLORS } from '../lib/gameColors';
  import {
    STAR_DOT,
    STAR_HOLE_RATIO,
    STAR_OUTER,
    starBandPath,
    starFillHole,
    starFillOuter,
  } from '../lib/noteShape';
  import { reducedMotion } from '../lib/press';
  import type { Point } from '../lib/types';

  /** 畫面範圍（盤面單位），中心在 (0, 0)。範圍越小，星星、箭頭和雲在畫面上越大（2026-12-10 使用者要大一點）。 */
  const SPAN = { x: 2.0, y: 0.8 };
  /** 弧線：起點星星、弧頂、終點（雲左邊那一團裡面）。和遊戲沿外圈走的弧形 Slide 一樣是一段圓弧。 */
  const START: Point = { x: -0.8, y: 0.2 };
  const APEX: Point = { x: -0.16, y: -0.25 };
  const END: Point = { x: 0.4, y: 0.12 };
  /**
   * OpenMoji 72×72 的畫布裡，雲（含 2 單位寬的黑色描邊）占 x 5～67、y 16.3～55.8。
   * 雲的寬度與右緣（盤面單位）；底邊貼齊示意圖的底部（使用者 2026-12-10：「雲直接放大到可以直接碰到圖區底部」）。
   */
  const CLOUD_ART = { size: 72, left: 5, right: 67, top: 16.3, bottom: 55.8 };
  const CLOUD_WIDTH = 0.92;
  /**
   * 「^^」兩隻笑眼（素材的 72×72 座標），置中在雲的形心 (36.2, 38.9)：左右對齊雲的中線 x=36，
   * 上下用形心而不是外框中心（36.0），雲的下半部比較寬，形心看起來才是正中間。
   */
  const FACE = 'M25.5 41 L29 37 L32.5 41 M39.5 41 L43 37 L46.5 41';
  const CLOUD_RIGHT = 0.97;

  /** 時間（秒）：先停在起點、等速滑行（照遊戲）、到了之後停一下再回到起始畫面。 */
  const WAIT = 0.55;
  const SLIDE = 1.0;
  const AFTER = 0.6;

  const discRadius = radiusPx(calibration);
  /**
   * 星星比盤面上的大 1.3 倍：示意圖縮得小，照原比例的話白邊一包，裡面的金黃色只剩一條細線。
   * 白邊寬度和盤面一樣（starFillOuter／starFillHole 量出來的那一圈），放大的部分都給金黃色。
   */
  const STAR_SCALE = 1.3;
  const STAR = {
    outer: STAR_OUTER * STAR_SCALE,
    hole: STAR_OUTER * STAR_HOLE_RATIO * STAR_SCALE,
    fillOuter: STAR_OUTER * STAR_SCALE - (STAR_OUTER - starFillOuter(radiusPx(calibration))),
    fillHole: STAR_OUTER * STAR_HOLE_RATIO * STAR_SCALE + (starFillHole(radiusPx(calibration)) - STAR_OUTER * STAR_HOLE_RATIO),
  };
  /** 黑色描邊（viewBox 單位）：螢幕上每邊約 1.5 px，比雲的描邊細一點，箭頭之間才不會糊成一條黑帶。 */
  const EDGE = 10;

  /** 過三點的圓弧，取樣成 Slide 路徑（u 是沿路徑的長度比例，弧上等距所以就是角度比例）。 */
  function arcThrough(a: Point, m: Point, b: Point, count = 48): { u: number; x: number; y: number }[] {
    const d = 2 * (a.x * (m.y - b.y) + m.x * (b.y - a.y) + b.x * (a.y - m.y));
    const sq = (p: Point) => p.x * p.x + p.y * p.y;
    const cx = (sq(a) * (m.y - b.y) + sq(m) * (b.y - a.y) + sq(b) * (a.y - m.y)) / d;
    const cy = (sq(a) * (b.x - m.x) + sq(m) * (a.x - b.x) + sq(b) * (m.x - a.x)) / d;
    const r = Math.hypot(a.x - cx, a.y - cy);
    const angle = (p: Point) => Math.atan2(p.y - cy, p.x - cx);
    const from = angle(a);
    // 從 a 經過 m 到 b：選會經過 m 的那個方向。
    let sweep = angle(b) - from;
    let toM = angle(m) - from;
    const wrap = (x: number) => ((x % (2 * Math.PI)) + 2 * Math.PI) % (2 * Math.PI);
    sweep = wrap(sweep);
    toM = wrap(toM);
    if (toM > sweep) sweep -= 2 * Math.PI;
    return Array.from({ length: count + 1 }, (_, i) => {
      const t = i / count;
      const theta = from + sweep * t;
      return { u: t, x: cx + Math.cos(theta) * r, y: cy + Math.sin(theta) * r };
    });
  }

  const samples = arcThrough(START, APEX, END);
  const strip = chevronStrip(samples, calibration);

  const corner = toStage(calibration, { x: -SPAN.x / 2, y: -SPAN.y / 2 });
  const viewBox = `${corner.x.toFixed(1)} ${corner.y.toFixed(1)} ${(SPAN.x * discRadius).toFixed(1)} ${(SPAN.y * discRadius).toFixed(1)}`;

  /** 雲的 <image> 位置：素材裡雲的右緣對到 CLOUD_RIGHT、底緣對到示意圖的底部。 */
  const cloud = (() => {
    const scale = (CLOUD_WIDTH * discRadius) / (CLOUD_ART.right - CLOUD_ART.left);
    const corner = toStage(calibration, { x: CLOUD_RIGHT, y: SPAN.y / 2 });
    // anchor：雲底邊的中點，雲彈一下時從這裡放大（素材四周有透明邊，不能用圖片框的底邊）。
    const anchor = { x: corner.x - ((CLOUD_ART.right - CLOUD_ART.left) / 2) * scale, y: corner.y };
    return {
      anchor,
      x: corner.x - CLOUD_ART.right * scale - anchor.x,
      y: corner.y - CLOUD_ART.bottom * scale - anchor.y,
      scale,
    };
  })();

  let u = $state(0);
  let hit = $state(false);
  /** 每回到起始畫面一次就加一，讓箭頭與星星重新淡入。 */
  let round = $state(0);
  let playing = false;
  let frame = 0;

  const remaining = $derived(u <= 0 ? 0 : firstRemaining(strip, u));
  const star = $derived.by(() => {
    const at = pointOnSamples(samples, u);
    const angle = directionOnSamples(samples, Math.min(u, 0.999));
    return {
      at: toStage(calibration, at),
      band: starBandPath(calibration, at, angle, STAR.outer, STAR.hole),
      fill: starBandPath(calibration, at, angle, STAR.fillOuter, STAR.fillHole),
    };
  });

  function play(): void {
    if (playing || reducedMotion()) return;
    playing = true;
    const start = performance.now();
    const tick = (now: number) => {
      const t = (now - start) / 1000;
      if (t < WAIT) {
        u = 0;
      } else if (t < WAIT + SLIDE) {
        u = (t - WAIT) / SLIDE;
      } else if (t < WAIT + SLIDE + AFTER) {
        u = 1;
        hit = true;
      } else {
        u = 0;
        hit = false;
        round += 1;
        playing = false;
        return;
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
<svg
  class="art"
  viewBox={viewBox}
  style:aspect-ratio={`${SPAN.x} / ${SPAN.y}`}
  style:--art-each={GAME_COLORS['each-line']}
  style:--art-slide={GAME_COLORS.slide}
  aria-hidden="true"
  onpointerenter={play}
>
  {#key round}
    <g class="track" class:is-back={round > 0}>
      {#each strip.pieces as piece, index (index)}
        {#if index >= remaining}
          <!-- 盤面上墊在箭頭底下的黑色陰影這裡不畫：不是黑底就會變成一整塊黑。只留每個箭頭自己的黑色描邊。 -->
          <path class="chevron" d={piece} stroke-width={EDGE} />
        {/if}
      {/each}
      <path class="star-band" d={star.band} stroke-width={EDGE} />
      <path class="star-fill" d={star.fill} />
      <circle class="star-dot" cx={star.at.x} cy={star.at.y} r={STAR_DOT * STAR_SCALE * discRadius} />
    </g>
  {/key}
  <!-- 雲蓋在最上面：星星滑到雲的邊緣就被雲吃掉。 -->
  <g transform={`translate(${cloud.anchor.x.toFixed(1)} ${cloud.anchor.y.toFixed(1)})`}>
    <g class="cloud" class:is-hit={hit}>
      <g transform={`translate(${cloud.x.toFixed(1)} ${cloud.y.toFixed(1)}) scale(${cloud.scale.toFixed(3)})`}>
        <image href={cloudUrl} width={CLOUD_ART.size} height={CLOUD_ART.size} />
        <!-- 雲上的「^^」笑眼（使用者 2026-12-10 要求）：素材的 72×72 座標，線寬與雲的描邊一樣是 2。 -->
        <path class="face" d={FACE} />
      </g>
    </g>
  </g>
</svg>

<style>
  /* 顏色寫在 <svg> 的 style 上（lib/gameColors.ts 的遊戲色），不隨配色、不跟「照遊戲上色」。
     星星照盤面上色時的畫法：外面一圈白邊、裡面填色；黑色描邊和雲一致。 */
  .art {
    --art-color: var(--art-each);
    display: block;
    width: 100%;
    height: auto;
    overflow: visible;
  }

  :global(:root[data-palette='studio']) .art {
    --art-color: var(--art-slide);
  }

  .chevron {
    fill: var(--art-color);
    stroke: #000;
    stroke-linejoin: round;
    paint-order: stroke;
  }

  .star-band {
    fill: #f6f8fc;
    fill-rule: evenodd;
    stroke: #000;
    stroke-linejoin: round;
    paint-order: stroke;
  }

  .star-fill {
    fill: var(--art-color);
    fill-rule: evenodd;
  }

  .star-dot {
    fill: var(--art-color);
  }

  .face {
    fill: none;
    stroke: #000;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  /* 雲坐在底部：彈一下時從底邊的中點往上放大（外層 <g> 已經移到那一點），不會蓋到下面的文字。 */
  .cloud {
    transform-origin: 0 0;
  }

  /* 星星進到雲裡：雲彈一下（盤面播放閃現的放大量級，帶回彈）。 */
  .cloud.is-hit {
    animation: cloud-hit 420ms var(--ease-spring);
  }

  @keyframes cloud-hit {
    0% {
      transform: scale(1);
    }
    40% {
      transform: scale(1.08);
    }
    100% {
      transform: scale(1);
    }
  }

  /* 回到起始畫面：軌道與星星淡入。 */
  .track.is-back {
    animation: track-back 280ms ease-out;
  }

  @keyframes track-back {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .cloud.is-hit,
    .track.is-back {
      animation: none;
    }
  }
</style>
