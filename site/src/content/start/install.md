---
title: 下載與啟動
description: 下載 Windows、macOS、Linux 版時，第一次開啟要注意的事。
order: 1
keywords: [安裝, 下載, exe, zip, 解壓縮, AppImage, deb, 打不開, 無法開啟, 執行, WebView2, 簽章, Gatekeeper, 執行權限]
---

<Mascot at="top">

還不清楚這個 MaiMotionDemo 在做什麼嗎？可以先看[認識 MaiMotionDemo](/intro/about)。

</Mascot>

## 去哪裡下載

MaiMotionDemo 是一款免安裝的桌面程式，到[下載頁](/download)下載最新版本，它會依你的系統把對應的檔案放在最上面。舊版本與每一版的更新內容在 GitHub 的發布頁，見[所有版本](https://github.com/silver0416/MaiMotionDemo/releases)。

各平台的檔名如下，`X.Y.Z` 是版本號：

| 平台 | 檔名 | 說明 |
| --- | --- | --- |
| Windows | `MaiMotionDemo-vX.Y.Z-windows-x64.exe` | 單一執行檔，下載後直接開啟 |
| macOS | `MaiMotionDemo-vX.Y.Z-macos-universal.zip` | 解壓縮後開啟 |
| Linux | `MaiMotionDemo-vX.Y.Z-linux-x64.AppImage` | 加上執行權限後開啟 |
| Linux | `MaiMotionDemo-vX.Y.Z-linux-x64.deb` | Debian／Ubuntu 系統可用的套件 |

分析全部都在你的電腦上完成，不需要帳號，也不需要另外裝 Node.js 或其他伺服器。

想自己從原始碼建置，見[從原始碼建置](/more/build)。

## Windows：下載後直接開

1. 下載 `-windows-x64.exe`。
2. 放到你想放的資料夾後開啟，不需要安裝。

Windows 版需要 **WebView2 Runtime**。如果你的電腦上沒有，到 [Microsoft WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) 下載安裝後再開一次。

<Callout tone="info" title="放在哪個資料夾有差嗎？">軟體更新會把新版下載到程式所在的資料夾，無法儲存時會改放到「下載」資料夾。</Callout>

更新的細節見[更新](/more/update)。

## macOS：第一次開啟要到系統設定允許開啟

1. 下載 `-macos-universal.zip`，解壓縮。
2. 第一次開啟時會出現無法打開的警告，先把警告關掉。
3. 到「系統設定 → 隱私權與安全性」下方的「安全性」，在 MaiMotionDemo 的提示旁點選「**強制打開**」。
4. 輸入密碼確認，就能開啟。之後不必再做。

macOS 版沒有簽章，所以第一次要用這個方式開啟。

## Linux：AppImage 或 deb

- **AppImage**：下載後先加上執行權限，再開啟。例如在終端機執行 `chmod +x MaiMotionDemo-*.AppImage`，或在檔案管理員的「內容／權限」裡勾選允許執行。之後有新版可以直接在程式裡更新，新版會下載到同一個資料夾
- **deb**：用系統的套件工具安裝，例如在終端機執行 `sudo apt install ./MaiMotionDemo-*.deb`，播放影片要用的套件會一起裝好。之後有新版可以直接在程式裡下載，安裝時輸入管理員密碼即可

## macOS 與 Linux 版的狀態

macOS 與 Linux 版由 GitHub Actions 自動建置，**還沒有在實機上完整測試**。另外，程式內的自動更新支援 Windows 與 Linux（AppImage、deb），macOS 有新版時要自己到[下載頁](/download)下載。遇到問題時，可以在「設定 → 錯誤紀錄」複製紀錄回報（見[遇到錯誤怎麼回報](/more/errors)）。
