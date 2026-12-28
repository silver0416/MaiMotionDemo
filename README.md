# MaiMotionDemo

把 simai 譜面變成可播放的左右手動作動畫，在 maimai 圓盤上呈現 Tap、Hold、Touch、Slide 的打法，並比較不同的雙手分配方案。

下載：[Windows x64](https://github.com/silver0416/MaiMotionDemo/releases/download/v1.5.2/MaiMotionDemo-v1.5.2-windows-x64.exe) · [macOS（universal）](https://github.com/silver0416/MaiMotionDemo/releases/download/v1.5.2/MaiMotionDemo-v1.5.2-macos-universal.zip) · [Linux AppImage](https://github.com/silver0416/MaiMotionDemo/releases/download/v1.5.2/MaiMotionDemo-v1.5.2-linux-x64.AppImage) · [Linux deb](https://github.com/silver0416/MaiMotionDemo/releases/download/v1.5.2/MaiMotionDemo-v1.5.2-linux-x64.deb) · [所有版本](https://github.com/silver0416/MaiMotionDemo/releases) · [使用手冊](USER_GUIDE.md)

## 使用

1. 下載執行檔後直接開啟，不需安裝。若 Windows 缺少 WebView2，請安裝 [Microsoft WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/)。macOS 與 Linux 版由 GitHub Actions 自動建置，未簽章：macOS 第一次開啟請在 Finder 按右鍵選「打開」；Linux 的 AppImage 需先加上執行權限。
2. 按左側「新增」貼上 simai 譜面或整份 `maidata.txt`，或按「搜尋譜面」從 simai Wiki、adxdls、Majdata 匯入。
3. 按「播放」觀看左右手動作；粉紅 **L** 是左手、藍色 **R** 是右手。

範例：

```text
(120){4}1,8,2,7,3,6,4,5,E
```

## 功能

- 支援常用 simai 記法：Tap、Hold、Touch、Touch Hold、Break、EX、煙火與各種 Slide 形狀
- 評分方式：預設是 TemotoAI-3（萌黄色），在人類動作 V4.3（兼顧移動、左右分工、連打與折返負荷）的結果上修正手順，再把整首譜前後一起看，決定每一步用哪隻手；基座 V4.3、V4.1、V4、V3.2、V3.1、V3，以及 TemotoAI-2 與 TemotoAI-1（以顏色區分）收在「顯示更多模型」
- Slide 預設沿星星畫到終點，一隻手的手掌能同時蓋住相鄰的線條或順手點到 Tap；可切換為依判定區跳區抄近
- 最多比較三種雙手方案，可在「參數」調整打法偏好後重新生成
- 使用 TemotoAI-3 時會標出模型沒把握的地方，檢查與標注時可以先看這些步驟
- 0.25×–2× 播放、拖曳定位、循環片段、點選音符查看分配
- 時間軸可加標籤（按 M 或雙擊時間軸上方），拖曳片段把手設定循環範圍
- 「音符」可一鍵選取目前播放時間最接近的音符
- 譜面紀錄可分資料夾、加標籤、篩選與排序；多選後可批量移動、加標籤、刪除，或把多份標記檔匯出成一個檔案、一次匯入
- 可匯入手順檔（`.maimotion-results.zip`），載入裡面的譜面不用再分析；標記指示檔（`.maimotion-task.json`）則用來請人標注指定的段落
- 「標註」記錄真人實際的左右手、Slide 換手與備註，可複製分享、匯入合併（「新增」也能直接貼標註檔），並和模型比對；逐顆清單可多選後一次標左右手、建立分組或分支
- 「影片同步」開獨立視窗對照 YouTube 手元影片或自己錄的影片：對齊一次後，選音符就自動慢速播放那一段；播放、暫停與速度兩個視窗同步，對齊會照譜面與影片記住
- 每次開啟自動檢查更新，可以直接在程式內下載新版並重新啟動，舊版會自動移除
- 「設定」可查看版本與應用程式種類、檢查更新、切換深淺模式與配色（預設、機台霓虹、暖墨、淺色工作室）、複製匯入錯誤紀錄回報，以及清除暫存或全部資料

## 注意

分析在本機完成。只有搜尋譜面時會連線 simai Wiki、adxdls 或 Majdata；使用影片同步時會從 GitHub 下載 yt-dlp（與 Deno），並連線 YouTube 搜尋、下載影片，影片只存在本機。結果是依規則推算的打法建議，不代表官方判定或唯一正確打法；「未找到可行方案」也不表示譜面無法遊玩。

## 授權

Copyright (C) 2026 maidx project

本專案的程式碼以 [GNU Affero General Public License v3.0](LICENSE)（AGPL-3.0）授權。任何人都可以使用、修改與散布；散布修改後的版本，或以修改後的版本提供網路服務時，必須以相同授權公開完整原始碼。本程式不附任何擔保，詳見授權全文。

以下內容不在上述授權範圍內：

- `models/` 下的模型檔（`.temoto`）：另行授權，尚未公告前保留所有權利。
- Google 雲端硬碟、Dropbox、Microsoft 的標誌：各公司的商標，依各自的品牌規範使用。
- 雲端同步介紹用的雲朵圖示：出自 [OpenMoji](https://openmoji.org/)，以 [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) 授權，已修改。
