# 雲端同步按鈕的標誌

各家的商標，只能照各自的品牌規範使用：不改顏色、不變形、不放在品牌色底上（設定頁用中性底的按鈕）。

| 檔案 | 來源 | 規範 |
| --- | --- | --- |
| `google-drive.png` | Google Drive 品牌頁提供的 `logo_drive_2026_color_2x_web_64dp.png`（www.gstatic.com），128×128 | https://developers.google.com/workspace/drive/api/guides/branding ：只能縮放；名稱寫全名「Google 雲端硬碟」 |
| `dropbox-glyph.svg` | Dropbox Brand Partner Toolkit 的 `Logos/Dropbox/Glyph/Glyph_128.svg`（brand.dropbox.com 連過去的官方資料夾），Dropbox Blue `#0061FE` | https://www.dropbox.com/developers/reference/branding-guide ：只用核准的標誌、不改色；正式核准會審查 |
| `microsoft-logo.svg` | 照「Sign in with Microsoft」按鈕裡的四色方塊畫（`#f25022`、`#7fba00`、`#00a4ef`、`#ffb900`，9×9 方塊間隔 1） | https://learn.microsoft.com/entra/identity-platform/howto-add-branding-in-apps ；OneDrive 的產品圖示要另外取得微軟授權，所以不用 |

2026-12-10 下載與取用，使用者同意。

# 雲端同步介紹通知的雲

| 檔案 | 來源 | 授權 |
| --- | --- | --- |
| `openmoji-cloud.svg` | OpenMoji 的 U+2601 雲（github.com/hfg-gmuend/openmoji `color/svg/2601.svg`），原檔不改 | **CC BY-SA 4.0**：要標出處（「OpenMoji – the open-source emoji and icon project. License: CC BY-SA 4.0」）；改過的版本要用同一個授權釋出 |

2026-12-10 使用者從 13 個候選裡選了這個，同意下載。用在 `components/SlideToCloudArt.svelte`（通知示意圖）。

示意圖在雲上面另外疊畫了「^^」笑眼（使用者要求；素材檔本身沒改）。雲加上笑眼算改作，所以這張示意圖也照 CC BY-SA 4.0 釋出：標出處時要一併寫「在 OpenMoji 的雲上加了表情」。出處放在設定的「版本與更新 → 版權聲明 → 素材出處」（2026-12-10 起在「版本資訊」，2026-12-12 使用者要求和程式的授權一起移到最下面的專屬區塊「版權聲明」；`components/SettingsDialog.svelte`），12/10 使用者嫌長，縮成「OpenMoji（CC BY-SA 4.0），已修改」：作者、授權（兩個都是連結）、有改作，這是授權要求的最少內容，不能再拿掉；要整句拿掉只能換成自己畫的雲。
