---
title: 如何推算手順
description: 演算法 + AI 模型
order: 2
keywords: [原理, 流程, 演算法, 成本, AI, TemotoAI, 怎麼算]
---

<IntroProgress />

MaiMotionDemo 的手順分兩步驟推算：先由演算法算出初步的解法，再由 AI 模型調整成符合一般人自然打法的結果。流程如下：

<Steps flow>
<Step icon="file-text">

**匯入譜面**：把以 bpm 與拍子為單位的 simai 譜面，轉換成以秒為單位的事件表。

</Step>
<Step icon="scale" key layer="第一層・演算法">

**演算法推算**：替各種可能的打法計算「成本」，例如手快速移動，雙手交叉，同一隻手太忙，都會讓成本變高。模型會取成本最低的打法作為初步解法。

</Step>
<Step icon="sparkles" key layer="第二層・AI 模型">

**AI 模型調整**：由 AI 模型（TemotoAI）調整初步解法中不自然、不合理的打法。

</Step>
<Step icon="play">

**播放結果**：在盤面上顯示雙手的動作。

</Step>
</Steps>

其中，為了訓練第 3 步中所使用的 AI 模型，我們需要玩家協助標注譜面以收集資料。

<Mascot>

「成本」可以想成「這樣打有多費力」。

雙手移動、交叉，一隻手忙不過來時，都會讓路徑成本變高。

</Mascot>
