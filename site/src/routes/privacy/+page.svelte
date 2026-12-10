<script lang="ts">
  import { SITE } from '$lib/nav';

  /**
   * 隱私權政策：App（含之後的雲端同步）與文件站怎麼處理資料。
   * Google 的 OAuth 品牌驗證、Dropbox 的正式核准都要一個公開、不用登入就能看的政策網址，首頁頁尾連到這裡。
   * 內容要跟程式實際的行為一致：App 多連一個網站、雲端同步多存一種資料、多一家雲端，都要回來改這頁並更新日期。
   * 後半是英文版（審查人員看的），兩邊要一起改。
   */

  const UPDATED = '2026-12-10';
  const ISSUES = `${SITE.github}/issues`;
  const title = `隱私權政策｜${SITE.name}`;
  const description = 'MaiMotionDemo 與本站如何處理你的資料：資料存在你自己的電腦與雲端空間，開發者收不到。';
  const url = `${SITE.origin}/privacy`;
</script>

<svelte:head>
  <title>{title}</title>
  <meta name="description" content={description} />
  <link rel="canonical" href={url} />
  <meta property="og:type" content="website" />
  <meta property="og:site_name" content={SITE.name} />
  <meta property="og:title" content="隱私權政策" />
  <meta property="og:description" content={description} />
  <meta property="og:url" content={url} />
  <meta property="og:locale" content="zh_TW" />
</svelte:head>

<div class="policy">
  <header class="head">
    <h1>隱私權政策</h1>
    <p class="updated">最後更新：<time class="mono" datetime={UPDATED}>{UPDATED}</time></p>
    <p class="lede">
      MaiMotionDemo 是開源的桌面程式。你的資料存在你自己的電腦上；使用雲端同步時，存在你自己的雲端空間。開發者沒有伺服器收集這些資料，也看不到它們。
    </p>
  </header>

  <div class="prose">
    <h2 id="local">存在電腦上的資料</h2>
    <p>
      譜面紀錄、真人標注、時間軸標籤、顯示設定與參數、偏好與錯誤紀錄，都存在你電腦上 MaiMotionDemo 自己的資料夾裡；分析也全部在你的電腦上完成。使用 MaiMotionDemo 不需要帳號，程式沒有使用統計、廣告或追蹤。
    </p>

    <h2 id="network">會連上網路的功能</h2>
    <p>以下功能會直接連到各個網站，連線時對方會看到你的 IP 位址等一般連線資訊，並照各網站自己的隱私權政策處理：</p>
    <ul>
      <li><strong>檢查更新</strong>：每次開啟程式時向 GitHub 查詢最新版本；更新時從 GitHub 下載新版。</li>
      <li><strong>搜尋與匯入譜面</strong>：你輸入的搜尋字會送到你選的譜面網站（Majdata、simai Wiki、adxdls），並從那裡下載譜面。</li>
      <li><strong>影片</strong>：搜尋、下載 YouTube 影片時直接連到 YouTube；第一次使用時從 GitHub 下載需要的工具。</li>
      <li><strong>手元影片辨識</strong>：第一次使用時下載辨識模型（來自 OpenMMLab 與 jsDelivr）。</li>
      <li><strong>雲端同步</strong>（選用）：見下一節。</li>
    </ul>

    <h2 id="sync">雲端同步</h2>
    <p>
      雲端同步預設關閉，要你自己在設定裡連結 Google 雲端硬碟、Dropbox 或 OneDrive 其中一個才會開始。同步的資料直接在你的電腦與你的雲端空間之間傳輸，不經過開發者的伺服器。
    </p>
    <h3 id="sync-access">能存取的範圍</h3>
    <ul>
      <li><strong>Google 雲端硬碟</strong>：只要求「應用程式資料」權限，只能讀寫 MaiMotionDemo 自己的隱藏資料夾，看不到你雲端硬碟裡的其他檔案。</li>
      <li><strong>Dropbox</strong>：只使用「應用程式資料夾」，也就是 Dropbox 裡 Apps（應用程式）資料夾底下以 MaiMotionDemo 命名的資料夾，看不到其他檔案。</li>
      <li>
        <strong>OneDrive</strong>（只支援個人 Microsoft 帳戶）：只要求「應用程式資料夾」權限，也就是 OneDrive 裡 Apps（應用程式）資料夾底下以 MaiMotionDemo 命名的資料夾，看不到其他檔案。
      </li>
      <li>Dropbox 與 OneDrive 的這個資料夾你自己也看得到；請不要移動或修改裡面的檔案，以免同步出錯。</li>
      <li>
        <strong>帳號資訊</strong>：連結時會讀取雲端帳號的名稱與電子郵件，只存在你的電腦上、顯示在設定頁，讓你確認連的是哪個帳號，不會上傳。OneDrive 為此另外要求「檢視基本個人資料」與「檢視電子郵件地址」權限。
      </li>
    </ul>
    <h3 id="sync-data">存了什麼</h3>
    <ul>
      <li>譜面紀錄：譜面原文、名稱、來源資訊、資料夾、標籤與時間軸標籤</li>
      <li>真人標注</li>
      <li>顯示設定、參數與部分偏好（例如外觀、標注者名稱）</li>
      <li>同步需要的資料：隨機產生的裝置代號與修改時間</li>
    </ul>
    <p>不會上傳：電腦上影片的檔案位置、視窗大小、分析結果的快取。</p>
    <h3 id="sync-use">怎麼使用</h3>
    <ul>
      <li>
        連結後取得的授權只存在你的電腦上：Windows 存在認證管理員、macOS 存在鑰匙圈，Linux 存在 MaiMotionDemo 資料夾裡只有你的帳號能讀的檔案。授權只用來存取上述資料夾與帳號資訊。
      </li>
      <li>這些資料只用來讓你的各台電腦保持一致。不用於廣告、不販售、不分享給任何人，也不用來訓練人工智慧或機器學習模型。開發者沒有任何管道讀取。</li>
      <li>
        MaiMotionDemo 使用與轉移從 Google API 取得的資訊，都會遵守
        <a href="https://developers.google.com/terms/api-services-user-data-policy" target="_blank" rel="noopener">Google API 服務使用者資料政策</a>，包括其中的「有限使用」規定。
      </li>
    </ul>
    <h3 id="sync-stop">停止與刪除</h3>
    <ul>
      <li>
        在設定裡中斷連結：刪除這台電腦上的授權資料與帳號資訊，這台電腦停止同步，電腦上的紀錄保留。授權不會向雲端撤銷，因為撤銷會讓你其他電腦也一起斷線。
      </li>
      <li>
        要讓所有電腦都停止存取，到 Google 帳戶的「第三方應用程式和服務」、Dropbox 的「已連結的應用程式」，或 Microsoft 帳戶的應用程式權限頁面（account.live.com/consent/Manage）撤銷 MaiMotionDemo 的存取權。
      </li>
      <li>刪除 Google 雲端硬碟上的資料：雲端硬碟的「設定 → 管理應用程式」找到 MaiMotionDemo，刪除隱藏的應用程式資料。</li>
      <li>刪除 Dropbox 或 OneDrive 上的資料：刪除 Apps（應用程式）底下的 MaiMotionDemo 資料夾。</li>
    </ul>

    <h2 id="site">本站</h2>
    <p>
      本站（{SITE.origin.replace('https://', '')}）是放在 Cloudflare 上的靜態網頁。站內搜尋會把你輸入的字送到本站的 Cloudflare Worker 計算相似度，搜尋字不會存檔，伺服器的紀錄也不包含它。外觀偏好存在你的瀏覽器裡。本站沒有分析工具、廣告或追蹤用的 cookie。
    </p>

    <h2 id="changes">本政策的修改</h2>
    <p>處理資料的方式有變動時會修改本頁，並更新上方的日期。</p>

    <h2 id="contact">聯絡方式</h2>
    <p>
      對本政策有任何問題，請到 <a href={ISSUES} target="_blank" rel="noopener">GitHub Issues</a> 提出。
    </p>
  </div>

  <div class="prose english" lang="en">
    <h2 id="english">Privacy Policy (English)</h2>
    <p>Last updated: <time class="mono" datetime={UPDATED}>{UPDATED}</time></p>
    <p>
      MaiMotionDemo is an open-source desktop application. Your data stays on your own computer and, if you turn on cloud sync, in your own cloud storage. The developer runs no server that collects this data and cannot see it.
    </p>

    <h3 id="en-local">Data on your computer</h3>
    <p>
      Chart records, hand annotations, timeline markers, display settings, parameters, preferences and the error log are stored in MaiMotionDemo's own folder on your computer, and all analysis runs locally. No account is required. The app has no usage statistics, advertising or tracking.
    </p>

    <h3 id="en-network">Features that connect to the internet</h3>
    <p>These features connect directly to the listed services, which see ordinary connection information such as your IP address and handle it under their own privacy policies:</p>
    <ul>
      <li><strong>Update check</strong>: on every launch the app asks GitHub for the latest release, and downloads updates from GitHub.</li>
      <li><strong>Chart search and import</strong>: your search terms are sent to the chart site you choose (Majdata, simai Wiki or adxdls), and charts are downloaded from it.</li>
      <li><strong>Videos</strong>: searching and downloading YouTube videos connects directly to YouTube; required tools are downloaded from GitHub on first use.</li>
      <li><strong>Hand-camera recognition</strong>: recognition models are downloaded from OpenMMLab and jsDelivr on first use.</li>
      <li><strong>Cloud sync</strong> (optional): see below.</li>
    </ul>

    <h3 id="en-sync">Cloud sync</h3>
    <p>
      Cloud sync is off by default and starts only after you connect one of Google Drive, Dropbox or OneDrive in the app's settings. Synced data travels directly between your computer and your own cloud storage and never passes through any server operated by the developer.
    </p>
    <ul>
      <li><strong>Google Drive</strong>: the app requests only the application data scope (<code>drive.appdata</code>). It can read and write only MaiMotionDemo's own hidden folder and cannot see any other file in your Drive.</li>
      <li><strong>Dropbox</strong>: the app uses only its app folder (a folder named after MaiMotionDemo under Apps) and cannot see any other file.</li>
      <li>
        <strong>OneDrive</strong> (personal Microsoft accounts only): the app requests only the app folder permission (<code>Files.ReadWrite.AppFolder</code>), a folder named after MaiMotionDemo under Apps, and cannot see any other file.
      </li>
      <li>The Dropbox and OneDrive app folders are visible to you. Please do not move or edit the files in them, as that can break syncing.</li>
      <li>
        <strong>Account information</strong>: when you connect, the app reads the name and email address of your cloud account. They are stored only on your computer and shown in the app's settings so you can tell which account is connected; they are never uploaded. For OneDrive the app additionally requests the basic profile and email permissions (<code>openid</code>, <code>profile</code>, <code>email</code>) for this purpose.
      </li>
      <li>
        <strong>What is stored</strong>: chart records (chart text, names, source information, folders, tags and timeline markers), hand annotations, display settings, parameters and some preferences (such as appearance and annotator name), plus data needed for syncing (a randomly generated device identifier and modification times). File locations of local videos, window sizes and analysis caches are not uploaded.
      </li>
      <li>
        <strong>How it is used</strong>: the authorization you grant is kept only on your computer: in Windows Credential Manager on Windows, in the Keychain on macOS, and on Linux in a file inside MaiMotionDemo's folder that only your user account can read. It is used only to access the folder and account information above. The data is used only to keep your computers in sync. It is not used for advertising, not sold, not shared with anyone and not used to train artificial intelligence or machine learning models. The developer has no way to read it.
      </li>
      <li>
        MaiMotionDemo's use and transfer to any other app of information received from Google APIs will adhere to the
        <a href="https://developers.google.com/terms/api-services-user-data-policy" target="_blank" rel="noopener">Google API Services User Data Policy</a>, including the Limited Use requirements.
      </li>
      <li>
        <strong>Stopping and deleting</strong>: disconnecting in the app's settings removes the authorization and account information from that computer and stops syncing there; your local records are kept. The authorization is not revoked with the cloud provider, because that would also disconnect your other computers. To stop access from all computers, revoke MaiMotionDemo under Third-party apps &amp; services in your Google Account, Connected apps in Dropbox, or the app permissions page of your Microsoft account (account.live.com/consent/Manage). To delete the synced data, open Google Drive settings, choose Manage apps, find MaiMotionDemo and delete its hidden app data, or delete the MaiMotionDemo folder under Apps in Dropbox or OneDrive.
      </li>
    </ul>

    <h3 id="en-site">This website</h3>
    <p>
      This website is a static site hosted on Cloudflare. Site search sends what you type to this site's Cloudflare Worker to compute similarity; search terms are not stored and are excluded from server logs. Your theme preference is kept in your browser. The site has no analytics, advertising or tracking cookies.
    </p>

    <h3 id="en-changes">Changes</h3>
    <p>If the way data is handled changes, this page will be updated together with the date above.</p>

    <h3 id="en-contact">Contact</h3>
    <p>
      Questions about this policy can be raised on <a href={ISSUES} target="_blank" rel="noopener">GitHub Issues</a>.
    </p>
  </div>
</div>

<style>
  .policy {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
    max-width: var(--prose-max);
    margin-inline: auto;
  }

  /* 寬螢幕：和內容頁的內文對齊（同下載頁）。 */
  @media (width >= 1280px) {
    .policy {
      margin-left: max(0px, calc((100% - (var(--prose-max) + var(--space-6) + var(--toc-w))) / 2));
    }
  }

  .head {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  /* 頁面標題：和內容頁一樣是內文 16px 的 1.75 倍。 */
  h1 {
    color: var(--c-text-strong);
    font-size: calc(var(--fs-prose) * 1.75);
    font-weight: 700;
    line-height: var(--lh-tight);
  }

  .updated {
    color: var(--c-text-dim);
    font-size: var(--fs-sm);
  }

  .lede {
    color: var(--c-text);
    font-size: var(--fs-prose);
    line-height: var(--lh-prose);
  }

  /* 英文版和中文版之間用一條分隔線隔開。 */
  .english {
    padding-top: var(--space-5);
    border-top: 1px solid var(--c-border);
  }
</style>
