<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Icon from './Icon.svelte';
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte';
  import Popover from './Popover.svelte';
  import Dropdown from './Dropdown.svelte';
  import OverallMemoDialog from './OverallMemoDialog.svelte';
  import { readPrefJson, writePrefJson } from '../lib/prefs';
  import {
    TAG_COLORS,
    cleanName,
    recordDate,
    recordLabeled,
    recordSearchText,
    recordTitle,
    recordTopLevel,
    records,
    type ChartRecord,
    type RecordFolder,
    type RecordTag,
  } from '../state/records.svelte';
  import { exportRecords } from '../state/recordsIO.svelte';
  import { isDone } from '../lib/labelTask';
  import { labelTask } from '../state/labelTask.svelte';
  import { saveExport, showSaved } from '../state/exportPrefs.svelte';
  import { errorLog } from '../state/errorLog.svelte';
  import { toasts } from '../state/toasts.svelte';
  import { session } from '../state/session.svelte';

  interface Props {
    onCreate: () => void;
    onSearch: () => void;
    onCollapse: () => void;
    onEdit: (record: ChartRecord) => void;
    onSettings: () => void;
    /** 開啟使用指南（文件站）；放在「設定」右邊。 */
    onGuide: () => void;
  }

  let { onCreate, onSearch, onCollapse, onEdit, onSettings, onGuide }: Props = $props();

  // ---- 檢視：資料夾、標籤篩選、文字篩選、排序（本機記住） ----

  type SortKey = 'created-desc' | 'created-asc' | 'opened' | 'name' | 'level' | 'labeled';
  const SORTS: { id: SortKey; label: string }[] = [
    { id: 'created-desc', label: '最新新增' },
    { id: 'created-asc', label: '最早新增' },
    { id: 'opened', label: '最近開啟' },
    { id: 'name', label: '名稱' },
    { id: 'level', label: '難度高到低' },
    { id: 'labeled', label: '標注最多' },
  ];
  /** 'all' 全部、'none' 未分類，其餘為資料夾 id。 */
  type FolderView = string;

  function readView(): { folder: FolderView; sort: SortKey; tags: string[]; hidden: string[] } {
    const names = (value: unknown) =>
      Array.isArray(value) ? value.filter((tag): tag is string => typeof tag === 'string') : [];
    const stored = readPrefJson('recordsView');
    const raw = (stored && typeof stored === 'object' ? stored : {}) as Record<string, unknown>;
    return {
      folder: typeof raw.folder === 'string' ? raw.folder : 'all',
      sort: SORTS.some((item) => item.id === raw.sort) ? (raw.sort as SortKey) : 'created-desc',
      tags: names(raw.tags),
      hidden: names(raw.hidden),
    };
  }

  const initial = readView();
  let folderView = $state<FolderView>(initial.folder);
  let sortKey = $state<SortKey>(initial.sort);
  let tagFilter = $state<string[]>(initial.tags);
  /** 隱藏的標籤：有任一個隱藏標籤的紀錄不出現在清單（優先於標籤篩選）。 */
  let hiddenTags = $state<string[]>(initial.hidden);
  let query = $state('');

  $effect(() => {
    // 只是方便下次開啟，寫不進去不影響使用。
    writePrefJson('recordsView', { folder: folderView, sort: sortKey, tags: tagFilter, hidden: hiddenTags });
  });

  // 資料夾或標籤被刪掉、改名後，檢視回到仍存在的項目。
  $effect(() => {
    if (!records.loaded) return;
    if (folderView !== 'all' && folderView !== 'none' && !records.folderById(folderView)) folderView = 'all';
    const knownHidden = hiddenTags.filter((tag) => records.tags.some((item) => item.name === tag));
    if (knownHidden.length !== hiddenTags.length) hiddenTags = knownHidden;
    // 隱藏的標籤不同時當篩選（改名合併進隱藏的標籤時會撞在一起）。
    const known = [...new Set(tagFilter)].filter(
      (tag) => records.tags.some((item) => item.name === tag) && !knownHidden.includes(tag),
    );
    if (known.length !== tagFilter.length) tagFilter = known;
  });

  const hiddenSet = $derived(new Set(hiddenTags));
  const isHidden = (record: ChartRecord) => (record.tags ?? []).some((tag) => hiddenSet.has(tag));
  /** 沒被隱藏的紀錄；資料夾與清單都只算這些。 */
  const shownItems = $derived(hiddenTags.length > 0 ? records.items.filter((record) => !isHidden(record)) : records.items);

  const folderCounts = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const record of shownItems) {
      const key = record.folder ?? 'none';
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    return counts;
  });

  // 隱藏的標籤算它藏了幾筆，其他標籤只算看得到的紀錄。
  const tagCounts = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const record of records.items) {
      const hidden = isHidden(record);
      for (const tag of record.tags ?? []) {
        if (hidden && !hiddenSet.has(tag)) continue;
        counts.set(tag, (counts.get(tag) ?? 0) + 1);
      }
    }
    return counts;
  });

  const collator = new Intl.Collator('zh-Hant', { numeric: true, sensitivity: 'base' });

  /** 符合資料夾、標籤與文字篩選的紀錄（還沒拿掉隱藏的）。 */
  const matched = $derived.by(() => {
    const needle = query.trim().toLowerCase();
    return records.items.filter((record) => {
      if (folderView === 'none' ? record.folder !== undefined : folderView !== 'all' && record.folder !== folderView) {
        return false;
      }
      if (tagFilter.length > 0 && !tagFilter.some((tag) => record.tags?.includes(tag))) return false;
      if (needle) {
        const text = `${recordSearchText(record)}\n${recordTitle(record).toLowerCase()}\n${(record.tags ?? []).join('\n').toLowerCase()}`;
        if (!text.includes(needle)) return false;
      }
      return true;
    });
  });

  /** 篩選後因為隱藏標籤而沒顯示的筆數。 */
  const hiddenHere = $derived(hiddenTags.length > 0 ? matched.filter(isHidden).length : 0);

  const visible = $derived.by(() => {
    const list = hiddenTags.length > 0 ? matched.filter((record) => !isHidden(record)) : [...matched];
    const byCreated = (a: ChartRecord, b: ChartRecord) => b.createdAt - a.createdAt;
    const compare: Record<SortKey, (a: ChartRecord, b: ChartRecord) => number> = {
      'created-desc': byCreated,
      'created-asc': (a, b) => a.createdAt - b.createdAt,
      opened: (a, b) => (records.opened[b.id] ?? 0) - (records.opened[a.id] ?? 0) || byCreated(a, b),
      name: (a, b) => collator.compare(recordTitle(a), recordTitle(b)) || byCreated(a, b),
      level: (a, b) => recordTopLevel(b) - recordTopLevel(a) || byCreated(a, b),
      labeled: (a, b) => recordLabeled(b) - recordLabeled(a) || byCreated(a, b),
    };
    return list.sort(compare[sortKey]);
  });

  const filtering = $derived(query.trim() !== '' || tagFilter.length > 0);

  /** 點標籤：隱藏中的先取消隱藏，否則切換篩選。 */
  function onTagClick(name: string) {
    if (hiddenSet.has(name)) {
      setTagHidden(name, false);
      return;
    }
    tagFilter = tagFilter.includes(name) ? tagFilter.filter((tag) => tag !== name) : [...tagFilter, name];
  }

  /** 隱藏或顯示整個標籤的紀錄；隱藏的標籤不同時當篩選。 */
  function setTagHidden(name: string, hide: boolean) {
    if (!hide) {
      hiddenTags = hiddenTags.filter((tag) => tag !== name);
      return;
    }
    if (hiddenSet.has(name)) return;
    const wasFilter = tagFilter.includes(name);
    const count = records.items.filter((record) => record.tags?.includes(name)).length;
    hiddenTags = [...hiddenTags, name];
    tagFilter = tagFilter.filter((tag) => tag !== name);
    toasts.show({
      id: 'records-tag-hide',
      tone: 'info',
      title: `已隱藏標籤「${name}」的紀錄`,
      body: `${count} 筆紀錄不會出現在清單，紀錄本身沒有刪除。點標籤可以再顯示。`,
      action: {
        label: '復原',
        icon: 'rotate-ccw',
        run: () => {
          hiddenTags = hiddenTags.filter((tag) => tag !== name);
          if (wasFilter && !tagFilter.includes(name)) tagFilter = [...tagFilter, name];
        },
      },
    });
  }

  // ---- 多選 ----

  let selected = $state<string[]>([]);
  let anchor: string | null = null;
  const selectedSet = $derived(new Set(selected));
  /**
   * 選取模式：右鍵「選取」、Ctrl／Shift 點選或 Ctrl+A 進入；此時點一下就加入或移出選取，
   * 不開啟譜面。選取的外觀與選取工具列都只在這個模式出現，一筆也一樣。
   */
  let selecting = $state(false);
  const multi = $derived(selecting);

  // 被刪掉或被隱藏標籤藏起來的紀錄不留在選取中，批量動作不會動到看不見的紀錄。
  $effect(() => {
    const ids = new Set(shownItems.map((record) => record.id));
    if (selected.some((id) => !ids.has(id))) selected = selected.filter((id) => ids.has(id));
  });

  // 選取清空（移出最後一筆、刪除選取的紀錄等）就結束選取模式，不會留下「已選 0 筆」。
  $effect(() => {
    if (selecting && selected.length === 0) clearSelection();
  });

  /** 工具列顯示的筆數；收起動畫期間維持最後的數字，不會閃成 0。 */
  let shownCount = $state(0);
  $effect(() => {
    if (selecting && selected.length > 0) shownCount = selected.length;
  });

  function selectOnly(id: string) {
    selected = [id];
    anchor = id;
  }

  /** 加入或移出選取；全部移出時結束選取模式。 */
  function toggleSelect(id: string) {
    selected = selectedSet.has(id) ? selected.filter((item) => item !== id) : [...selected, id];
    anchor = id;
    selecting = true;
  }

  function selectRange(id: string, additive: boolean) {
    const order = visible.map((record) => record.id);
    const from = anchor ? order.indexOf(anchor) : -1;
    const to = order.indexOf(id);
    if (from < 0 || to < 0) {
      selectOnly(id);
      return;
    }
    const range = order.slice(Math.min(from, to), Math.max(from, to) + 1);
    selected = additive ? [...new Set([...selected, ...range])] : range;
    selecting = true;
  }

  function selectAllVisible() {
    selected = visible.map((record) => record.id);
    anchor = selected[0] ?? null;
    if (selected.length > 0) selecting = true;
  }

  function clearSelection() {
    selecting = false;
    selected = records.activeId ? [records.activeId] : [];
    confirmingBulk = false;
  }

  /** 右鍵「選取」：進入選取模式並加入這筆。 */
  function startSelecting(id: string) {
    if (!multi) selected = [];
    selecting = true;
    if (!selected.includes(id)) selected = [...selected, id];
    anchor = id;
  }

  /** 依目前清單順序排列的選取。 */
  function orderedSelection(): string[] {
    const order = visible.map((record) => record.id);
    return [...selected].sort((a, b) => {
      const ia = order.indexOf(a);
      const ib = order.indexOf(b);
      return (ia < 0 ? Infinity : ia) - (ib < 0 ? Infinity : ib);
    });
  }

  function onRowClick(record: ChartRecord, event: MouseEvent) {
    confirmingId = null;
    if (event.shiftKey) {
      selectRange(record.id, event.ctrlKey || event.metaKey);
      return;
    }
    if (event.ctrlKey || event.metaKey || selecting) {
      // 剛進入選取模式時從空的開始，目前開啟的譜面不會自動算在內。
      if (!selecting) selected = [];
      toggleSelect(record.id);
      return;
    }
    selectOnly(record.id);
    void open(record);
  }

  function onListKeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      selectAllVisible();
    } else if (event.key === 'Escape' && multi) {
      event.preventDefault();
      clearSelection();
    }
  }

  // ---- 右鍵選單 ----

  /** 三點按鈕與右鍵共用同一個選單；fromButton 決定關閉後焦點回到哪裡。 */
  let menu = $state<{ id: string; x: number; y: number; align: 'start' | 'end'; fromButton: boolean } | null>(null);
  const menuRecord = $derived(menu ? records.get(menu.id) : null);
  const menuBulk = $derived(menu !== null && multi && selectedSet.has(menu.id));

  const menuItems = $derived.by((): MenuItem[] => {
    if (menuBulk) {
      const n = selected.length;
      return [
        { id: 'export', label: `匯出 ${n} 份標記檔`, icon: 'download' },
        { id: 'tag', label: `標籤（${n} 筆）…`, icon: 'tag' },
        { id: 'folder', label: `移到資料夾（${n} 筆）…`, icon: 'folder' },
        { id: 'unselect', label: '取消選取這筆', icon: 'circle-dot', divider: true },
        { id: 'select-all', label: '全選目前清單', icon: 'list-checks' },
        { id: 'clear', label: '結束選取', icon: 'x' },
        { id: 'delete', label: `刪除 ${n} 筆`, icon: 'trash', danger: true, divider: true },
      ];
    }
    return [
      { id: 'edit', label: '查看／編輯', icon: 'pencil' },
      { id: 'memo', label: '整首備註…', icon: 'text-cursor' },
      { id: 'export', label: '匯出標記檔', icon: 'download' },
      { id: 'tag', label: '標籤…', icon: 'tag' },
      { id: 'folder', label: '移到資料夾…', icon: 'folder' },
      { id: 'select', label: selecting ? '加入選取' : '選取', icon: 'circle-check', divider: true },
      { id: 'select-all', label: '全選目前清單', icon: 'list-checks' },
      { id: 'delete', label: '刪除', icon: 'trash', danger: true, divider: true },
    ];
  });

  function openMenuFromButton(record: ChartRecord, event: MouseEvent) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    if (menu?.id === record.id && menu.fromButton) {
      menu = null;
      return;
    }
    confirmingId = null;
    if (!selectedSet.has(record.id) && !selecting) selectOnly(record.id);
    menu = { id: record.id, x: rect.right, y: rect.bottom + 4, align: 'end', fromButton: true };
  }

  function openContextMenu(record: ChartRecord, event: MouseEvent) {
    event.preventDefault();
    confirmingId = null;
    if (!selectedSet.has(record.id) && !selecting) selectOnly(record.id);
    menu = { id: record.id, x: event.clientX, y: event.clientY, align: 'start', fromButton: false };
  }

  async function closeMenu(focusBack: boolean) {
    const current = menu;
    menu = null;
    if (!focusBack || !current || !listEl) return;
    await tick();
    const row = listEl.querySelector(`[data-record-id="${CSS.escape(current.id)}"]`);
    row?.querySelector<HTMLElement>(current.fromButton ? '.more' : '.open')?.focus();
  }

  async function selectMenu(action: string) {
    const current = menu;
    const record = menuRecord;
    const bulk = menuBulk;
    menu = null;
    if (!record || !current) return;
    const ids = bulk ? orderedSelection() : [record.id];
    const at = { x: current.x, y: current.y, align: current.align };
    switch (action) {
      case 'edit':
        onEdit(record);
        break;
      case 'memo':
        memoRecord = record;
        break;
      case 'export':
        await exportIds(ids);
        break;
      case 'tag':
        picker = { kind: 'tag', ids, ...at };
        break;
      case 'folder':
        picker = { kind: 'folder', ids, ...at };
        break;
      case 'select':
        startSelecting(record.id);
        break;
      case 'unselect':
        toggleSelect(record.id);
        break;
      case 'select-all':
        selecting = true;
        selectAllVisible();
        break;
      case 'clear':
        clearSelection();
        break;
      case 'delete':
        if (bulk) {
          confirmingBulk = true;
        } else {
          confirmingId = record.id;
          await tick();
          focusCancel(listEl);
        }
        break;
    }
  }

  /** 列上按 Shift+F10 或選單鍵，和右鍵一樣打開選單。 */
  function onRowKeydown(record: ChartRecord, event: KeyboardEvent) {
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
      confirmingId = null;
      if (!selectedSet.has(record.id) && !selecting) selectOnly(record.id);
      menu = { id: record.id, x: rect.left + 24, y: rect.bottom, align: 'start', fromButton: false };
    } else if (event.key === ' ' && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      toggleSelect(record.id);
    }
  }

  /** 右鍵「整首備註…」打開的紀錄；null 表示對話框關著。 */
  let memoRecord = $state<ChartRecord | null>(null);

  // ---- 資料夾／標籤的選擇與管理（浮動面板） ----

  type Picker =
    | { kind: 'tag' | 'folder'; ids: string[] }
    | { kind: 'new-folder' }
    | { kind: 'rename-folder'; folder: RecordFolder }
    | { kind: 'rename-tag'; tag: RecordTag }
    | { kind: 'tag-color'; tag: RecordTag };
  let picker = $state<(Picker & { x: number; y: number; align: 'start' | 'end' }) | null>(null);
  let pickerText = $state('');
  let pickerError = $state('');

  $effect(() => {
    if (!picker) return;
    pickerText = picker.kind === 'rename-folder' ? picker.folder.name : picker.kind === 'rename-tag' ? picker.tag.name : '';
    pickerError = '';
  });

  function closePicker() {
    picker = null;
  }

  function tagState(ids: string[], name: string): 'all' | 'some' | 'none' {
    const count = ids.filter((id) => records.get(id)?.tags?.includes(name)).length;
    return count === 0 ? 'none' : count === ids.length ? 'all' : 'some';
  }

  function commonFolder(ids: string[]): string | null | undefined {
    const folders = new Set(ids.map((id) => records.get(id)?.folder ?? null));
    return folders.size === 1 ? [...folders][0] : undefined;
  }

  function toggleTag(ids: string[], name: string) {
    records.setTag(ids, name, tagState(ids, name) !== 'all');
  }

  function submitPicker(event: SubmitEvent) {
    event.preventDefault();
    if (!picker) return;
    const name = cleanName(pickerText);
    if (!name) {
      pickerError = '請輸入名稱。';
      return;
    }
    switch (picker.kind) {
      case 'tag':
        records.setTag(picker.ids, name, true);
        pickerText = '';
        break;
      case 'folder': {
        const folder = records.createFolder(name);
        if (folder) moveIds(picker.ids, folder);
        closePicker();
        break;
      }
      case 'new-folder': {
        const folder = records.createFolder(name);
        if (folder) folderView = folder.id;
        closePicker();
        break;
      }
      case 'rename-folder':
        if (!records.renameFolder(picker.folder.id, name)) {
          pickerError = '已經有同名的資料夾。';
          return;
        }
        closePicker();
        break;
      case 'rename-tag': {
        const from = picker.tag.name;
        // 改成已有的標籤名稱時兩個合併，隱藏與否跟著原本就叫這個名字的標籤。
        const merged = name !== from && records.tags.some((tag) => tag.name === name);
        records.renameTag(from, name);
        tagFilter = tagFilter.map((tag) => (tag === from ? name : tag));
        hiddenTags = merged
          ? hiddenTags.filter((tag) => tag !== from)
          : hiddenTags.map((tag) => (tag === from ? name : tag));
        closePicker();
        break;
      }
    }
  }

  function moveIds(ids: string[], folder: RecordFolder | null) {
    records.moveTo(ids, folder?.id ?? null);
    toasts.show({
      id: 'records-move',
      tone: 'ok',
      title: folder ? `已移到「${folder.name}」` : '已移到未分類',
      body: `${ids.length} 筆紀錄`,
    });
  }

  function pickerAt(event: MouseEvent, align: 'start' | 'end' = 'start') {
    if (event.type === 'contextmenu') return { x: event.clientX, y: event.clientY, align };
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    return { x: align === 'end' ? rect.right : rect.left, y: rect.bottom + 4, align };
  }

  // 資料夾與標籤的右鍵選單（和紀錄的選單分開）。
  let chipMenu = $state<
    | { kind: 'folder'; folder: RecordFolder; x: number; y: number }
    | { kind: 'tag'; tag: RecordTag; x: number; y: number }
    | null
  >(null);

  const chipItems = $derived.by((): MenuItem[] => {
    if (!chipMenu) return [];
    if (chipMenu.kind === 'folder') {
      return [
        { id: 'rename', label: '重新命名', icon: 'pencil' },
        { id: 'export', label: '匯出資料夾內的標記檔', icon: 'download' },
        { id: 'delete', label: '刪除資料夾', icon: 'trash', danger: true, divider: true },
      ];
    }
    const hidden = hiddenSet.has(chipMenu.tag.name);
    return [
      hidden
        ? { id: 'show', label: '顯示這個標籤的紀錄', icon: 'eye' }
        : { id: 'hide', label: '隱藏這個標籤的紀錄', icon: 'eye-off' },
      { id: 'rename', label: '重新命名', icon: 'pencil', divider: true },
      { id: 'color', label: '換顏色', icon: 'circle-dot' },
      { id: 'delete', label: '刪除標籤', icon: 'trash', danger: true, divider: true },
    ];
  });

  function openChipMenu(target: { kind: 'folder'; folder: RecordFolder } | { kind: 'tag'; tag: RecordTag }, event: MouseEvent) {
    event.preventDefault();
    chipMenu = { ...target, x: event.clientX, y: event.clientY } as typeof chipMenu;
  }

  async function selectChipMenu(action: string) {
    const current = chipMenu;
    chipMenu = null;
    if (!current) return;
    const at = { x: current.x, y: current.y, align: 'start' as const };
    if (current.kind === 'folder') {
      const { folder } = current;
      if (action === 'rename') picker = { kind: 'rename-folder', folder, ...at };
      if (action === 'export') {
        await exportIds(visibleIn(folder.id));
      }
      if (action === 'delete') {
        const moved = records.deleteFolder(folder.id);
        toasts.show({
          id: 'records-folder-delete',
          tone: 'info',
          title: `已刪除資料夾「${folder.name}」`,
          body: moved.length > 0 ? `${moved.length} 筆紀錄改到未分類，紀錄本身沒有刪除。` : undefined,
          action: { label: '復原', icon: 'rotate-ccw', run: () => records.restoreFolder(folder, moved) },
        });
      }
    } else {
      const { tag } = current;
      if (action === 'hide' || action === 'show') setTagHidden(tag.name, action === 'hide');
      if (action === 'rename') picker = { kind: 'rename-tag', tag, ...at };
      if (action === 'color') picker = { kind: 'tag-color', tag, ...at };
      if (action === 'delete') {
        const wasHidden = hiddenSet.has(tag.name);
        const tagged = records.deleteTag(tag.name);
        toasts.show({
          id: 'records-tag-delete',
          tone: 'info',
          title: `已刪除標籤「${tag.name}」`,
          body: tagged.length > 0 ? `從 ${tagged.length} 筆紀錄拿掉。` : undefined,
          action: {
            label: '復原',
            icon: 'rotate-ccw',
            run: () => {
              records.createTag(tag.name, tag.color);
              records.setTag(tagged, tag.name, true);
              if (wasHidden && !hiddenTags.includes(tag.name)) hiddenTags = [...hiddenTags, tag.name];
            },
          },
        });
      }
    }
  }

  /** 資料夾內的紀錄，依目前的排序。 */
  function visibleIn(folderId: string): string[] {
    const inFolder = records.items.filter((record) => record.folder === folderId).map((record) => record.id);
    const order = new Map(visible.map((record, index) => [record.id, index]));
    return inFolder.sort((a, b) => (order.get(a) ?? Infinity) - (order.get(b) ?? Infinity));
  }

  // ---- 拖曳紀錄到資料夾或標籤 ----

  const DRAG_TYPE = 'application/x-maimotion-records';
  let dropTarget = $state<string | null>(null);

  function onDragStart(record: ChartRecord, event: DragEvent) {
    const ids = selectedSet.has(record.id) ? orderedSelection() : [record.id];
    event.dataTransfer?.setData(DRAG_TYPE, JSON.stringify(ids));
    event.dataTransfer?.setData('text/plain', ids.map((id) => recordTitle(records.get(id)!)).join('\n'));
    if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
  }

  function dragIds(event: DragEvent): string[] | null {
    try {
      const raw = event.dataTransfer?.getData(DRAG_TYPE);
      const ids = raw ? (JSON.parse(raw) as unknown) : null;
      return Array.isArray(ids) ? ids.filter((id): id is string => typeof id === 'string') : null;
    } catch {
      return null;
    }
  }

  function onDragOver(key: string, event: DragEvent) {
    if (!event.dataTransfer?.types.includes(DRAG_TYPE)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'move';
    dropTarget = key;
  }

  function onDropFolder(folder: RecordFolder | null, event: DragEvent) {
    dropTarget = null;
    const ids = dragIds(event);
    if (!ids) return;
    event.preventDefault();
    moveIds(ids, folder);
  }

  function onDropTag(tag: RecordTag, event: DragEvent) {
    dropTarget = null;
    const ids = dragIds(event);
    if (!ids) return;
    event.preventDefault();
    records.setTag(ids, tag.name, true);
    toasts.show({ id: 'records-tag', tone: 'ok', title: `已加上標籤「${tag.name}」`, body: `${ids.length} 筆紀錄` });
  }

  // ---- 匯出／匯入 ----

  let exporting = $state(false);

  async function exportIds(ids: string[]) {
    if (ids.length === 0 || exporting) return;
    exporting = true;
    try {
      const result = await exportRecords(ids);
      if (!result) return;
      const path = await saveExport(result.text, result.fileName);
      if (!path) return;
      const notes = [];
      if (result.unlabeled > 0) notes.push(`${result.unlabeled} 份還沒有手順（仍附原譜與整理資訊）`);
      if (result.unordered > 0) notes.push(`${result.unordered} 份沒有解析結果，Notes 依時間排列`);
      showSaved('records-export', `已匯出 ${result.count} 份標記檔`, path, notes.join('；') || undefined);
    } catch (error) {
      toasts.show({ id: 'records-export', tone: 'error', title: '匯出失敗', body: String(error) });
    } finally {
      exporting = false;
    }
  }

  // ---- 刪除 ----

  /** 單筆刪除要按兩次：第一次只把該列切成確認狀態。 */
  let confirmingId = $state<string | null>(null);
  let confirmingBulk = $state(false);

  /** 某一列切成確認狀態後，焦點先放在「取消」，誤按 Enter 不會直接刪掉。 */
  function focusCancel(list: HTMLElement | null) {
    list?.querySelector<HTMLElement>('.confirm .btn:not(.btn--danger)')?.focus();
  }

  function remove(record: ChartRecord) {
    const wasActive = records.activeId === record.id;
    const removed = records.removeMany([record.id]);
    confirmingId = null;
    if (wasActive) session.clearResult();
    offerRestore(removed);
  }

  function removeSelected() {
    const ids = orderedSelection();
    const wasActive = records.activeId !== null && ids.includes(records.activeId);
    const removed = records.removeMany(ids);
    confirmingBulk = false;
    selected = [];
    if (wasActive) session.clearResult();
    offerRestore(removed);
  }

  function offerRestore(removed: ChartRecord[]) {
    if (removed.length === 0) return;
    toasts.show({
      id: 'records-delete',
      tone: 'info',
      title: removed.length === 1 ? `已刪除「${recordTitle(removed[0])}」` : `已刪除 ${removed.length} 筆紀錄`,
      body: '標注與時間軸標籤一起刪除；按「復原」可以放回來。',
      action: { label: '復原', icon: 'rotate-ccw', run: () => records.restore(removed) },
    });
  }

  // ---- 開啟 ----

  let listEl: HTMLElement | null = $state(null);

  // 從搜尋視窗跳到既有紀錄時，把那一列捲進可視範圍並選取。
  // 只跟著開啟中的紀錄（與清單元素）重跑：選取改變不能觸發，否則在別列按右鍵時
  // 選取會被拉回開啟中的那筆、清單捲回去，捲動又把剛開的右鍵選單關掉。
  $effect(() => {
    const id = records.activeId;
    const list = listEl;
    // 標記指示檔的曲目不在這份清單裡。
    if (!id || labelTask.current) return;
    untrack(() => {
      if (!multi && selected[0] !== id) selectOnly(id);
    });
    list?.querySelector(`[data-record-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'nearest' });
  });

  // 分析中點別的譜直接中斷換過去，不必等。瀏覽器預覽沒有核心，只能開啟已快取的分析。
  async function open(record: ChartRecord) {
    records.activeId = record.id;
    await session.load(record.source);
  }

  const folderName = (id: string | undefined) => records.folderById(id)?.name;

  // ---- 標記指示檔：一份一列，排在譜面紀錄上面 ----

  const taskRows = $derived(
    labelTask.tasks.map((task) => {
      const total = labelTask.total(task.id);
      const done = isDone(total);
      return {
        id: task.id,
        title: task.title,
        done,
        note: `${done ? '全部標完' : `已標 ${total.done}／${total.total} 段`}・${task.items.length} 首`,
        active: labelTask.current?.task.id === task.id,
      };
    }),
  );
  type TaskRow = (typeof taskRows)[number];

  const TASK_MENU: MenuItem[] = [
    { id: 'export', label: '匯出標記檔', icon: 'download' },
    { id: 'remove', label: '移除', icon: 'trash', danger: true, divider: true },
  ];
  let taskMenu = $state<{ task: TaskRow; x: number; y: number; align: 'start' | 'end'; from: HTMLElement } | null>(null);
  /** 移除也要按兩次，和刪除紀錄一樣。 */
  let confirmingTask = $state<string | null>(null);
  let taskListEl: HTMLElement | null = $state(null);

  function openTaskMenu(task: TaskRow, event: MouseEvent | KeyboardEvent, from: HTMLElement) {
    event.preventDefault();
    confirmingTask = null;
    const rect = from.getBoundingClientRect();
    if (event.type === 'contextmenu') {
      const { clientX: x, clientY: y } = event as MouseEvent;
      taskMenu = { task, x, y, align: 'start', from };
    } else if (event.type === 'click') {
      taskMenu = { task, x: rect.right, y: rect.bottom + 4, align: 'end', from };
    } else {
      taskMenu = { task, x: rect.left + 24, y: rect.bottom, align: 'start', from };
    }
  }

  async function selectTaskMenu(action: string) {
    const id = taskMenu?.task.id;
    taskMenu = null;
    if (!id) return;
    if (action === 'export') {
      void labelTask.export(id);
      return;
    }
    confirmingTask = id;
    await tick();
    focusCancel(taskListEl);
  }

  function removeTask(id: string) {
    confirmingTask = null;
    labelTask.remove(id);
  }

  function closeTaskMenu(focusBack: boolean) {
    const from = taskMenu?.from;
    taskMenu = null;
    if (focusBack) from?.focus();
  }
</script>

{#snippet confirmRow(question: string, label: string, onYes: () => void, onNo: () => void)}
  <div class="confirm">
    <span class="small">{question}</span>
    <div class="row">
      <button class="btn btn--danger" onclick={onYes}><Icon name="trash" />{label}</button>
      <button class="btn" onclick={onNo}><Icon name="x" />取消</button>
    </div>
  </div>
{/snippet}

<div class="records">
  <div class="records-head">
    <button id="records-collapse" class="btn btn--ghost btn--wide press-squash" onclick={onCollapse}>
      <span class="lead"><Icon name="chevron-left" size={16} /></span>收合側欄
    </button>
    <button class="btn btn--ghost btn--wide" onclick={onCreate}>
      <span class="lead lead--disc"><Icon name="plus" size={14} /></span>新增
    </button>
    <button class="btn btn--ghost btn--wide" onclick={onSearch}>
      <span class="lead lead--disc"><Icon name="search" size={14} /></span>搜尋譜面
    </button>
  </div>

  <div class="swap swap--title" class:is-shut={multi} inert={multi}>
    <div class="records-title">
      <span>譜面紀錄</span>
      <span class="mono"
        >{filtering || folderView !== 'all' || visible.length !== records.items.length
          ? `${visible.length} / ${records.items.length}`
          : records.items.length}</span
      >
    </div>
  </div>

  <div class="tools">
    <div class="chips" role="group" aria-label="資料夾">
      <button
        class="chip"
        class:is-on={folderView === 'all'}
        aria-pressed={folderView === 'all'}
        onclick={() => (folderView = 'all')}
      >
        全部<span class="chip-count">{shownItems.length}</span>
      </button>
      <button
        class="chip"
        class:is-on={folderView === 'none'}
        class:is-drop={dropTarget === 'folder:none'}
        aria-pressed={folderView === 'none'}
        onclick={() => (folderView = 'none')}
        ondragover={(event) => onDragOver('folder:none', event)}
        ondragleave={() => (dropTarget = null)}
        ondrop={(event) => onDropFolder(null, event)}
        title="沒有放進資料夾的紀錄；把紀錄拖到這裡移出資料夾"
      >
        未分類<span class="chip-count">{folderCounts.get('none') ?? 0}</span>
      </button>
      {#each records.folders as folder (folder.id)}
        <button
          class="chip"
          class:is-on={folderView === folder.id}
          class:is-drop={dropTarget === `folder:${folder.id}`}
          aria-pressed={folderView === folder.id}
          onclick={() => (folderView = folder.id)}
          oncontextmenu={(event) => openChipMenu({ kind: 'folder', folder }, event)}
          ondragover={(event) => onDragOver(`folder:${folder.id}`, event)}
          ondragleave={() => (dropTarget = null)}
          ondrop={(event) => onDropFolder(folder, event)}
          title="右鍵：重新命名、匯出或刪除；可以把紀錄拖進來"
        >
          <Icon name="folder" size={12} />{folder.name}<span class="chip-count">{folderCounts.get(folder.id) ?? 0}</span>
        </button>
      {/each}
      <button
        class="chip chip--icon"
        onclick={(event) => (picker = { kind: 'new-folder', ...pickerAt(event) })}
        aria-label="新增資料夾"
        title="新增資料夾"
      >
        <Icon name="folder-plus" size={13} />
      </button>
    </div>

    {#if records.tags.length > 0}
      <div class="chips" role="group" aria-label="依標籤篩選（符合任一）">
        {#each records.tags as tag (tag.name)}
          {@const hidden = hiddenSet.has(tag.name)}
          <button
            class="chip"
            class:is-on={tagFilter.includes(tag.name)}
            class:is-hidden={hidden}
            class:is-drop={dropTarget === `tag:${tag.name}`}
            aria-pressed={tagFilter.includes(tag.name)}
            onclick={() => onTagClick(tag.name)}
            oncontextmenu={(event) => openChipMenu({ kind: 'tag', tag }, event)}
            ondragover={(event) => onDragOver(`tag:${tag.name}`, event)}
            ondragleave={() => (dropTarget = null)}
            ondrop={(event) => onDropTag(tag, event)}
            title={hidden
              ? '已隱藏：有這個標籤的紀錄不會出現在清單。點一下再顯示；右鍵改名、換色或刪除'
              : '點選篩選（符合任一）；右鍵隱藏、改名、換色或刪除；可以把紀錄拖到這裡加上標籤'}
          >
            {#if hidden}
              <Icon name="eye-off" size={12} />
            {:else}
              <span class="dot" style={`background:${tag.color}`}></span>
            {/if}{tag.name}{#if hidden}<span class="sr-only">（已隱藏）</span>{/if}<span class="chip-count"
              >{tagCounts.get(tag.name) ?? 0}</span
            >
          </button>
        {/each}
      </div>
    {/if}

    <div class="filter-row">
      <label class="filter">
        <span class="sr-only">篩選譜面紀錄</span>
        <Icon name="search" size={13} />
        <input class="filter-input" type="search" placeholder="篩選名稱、曲師、標籤" bind:value={query} />
        {#if filtering}
          <button
            class="filter-clear"
            onclick={(event) => {
              event.preventDefault();
              query = '';
              tagFilter = [];
            }}
            aria-label="清除篩選"
            title="清除文字與標籤篩選"
          >
            <Icon name="x" size={12} />
          </button>
        {/if}
      </label>
      <span class="sort">
        <Dropdown
          options={SORTS}
          value={sortKey}
          onChange={(next) => (sortKey = next)}
          label="排列方式"
          title="排列方式"
          icon="arrow-up-down"
        />
      </span>
    </div>

    {#if hiddenHere > 0}
      <div class="hidden-row xsmall muted">
        <Icon name="eye-off" size={12} />
        <span>隱藏了 <span class="mono">{hiddenHere}</span> 筆</span>
        <button class="chip" onclick={() => (hiddenTags = [])} title="取消所有標籤的隱藏">全部顯示</button>
      </div>
    {/if}
  </div>

  <div class="swap swap--bar" class:is-shut={!multi} inert={!multi}>
    <div class="selection" role="toolbar" aria-label="選取的紀錄">
      {#if confirmingBulk}
        <span class="small">刪除 {selected.length} 筆紀錄？</span>
        <span class="spacer"></span>
        <button class="btn btn--danger" onclick={removeSelected}><Icon name="trash" />刪除</button>
        <button class="btn" onclick={() => (confirmingBulk = false)}><Icon name="x" />取消</button>
      {:else}
        <span class="small">已選 <strong>{shownCount}</strong> 筆</span>
        <span class="spacer"></span>
        <button
          class="btn btn--icon"
          onclick={() => exportIds(orderedSelection())}
          disabled={exporting || selected.length === 0}
          aria-label="匯出標記檔"
          title="匯出標記檔（一個檔案）"
        >
          <Icon name={exporting ? 'loader' : 'download'} spin={exporting} size={15} />
        </button>
        <button
          class="btn btn--icon"
          onclick={(event) => (picker = { kind: 'tag', ids: orderedSelection(), ...pickerAt(event, 'end') })}
          disabled={selected.length === 0}
          aria-label="標籤"
          title="加上或拿掉標籤"
        >
          <Icon name="tag" size={15} />
        </button>
        <button
          class="btn btn--icon"
          onclick={(event) => (picker = { kind: 'folder', ids: orderedSelection(), ...pickerAt(event, 'end') })}
          disabled={selected.length === 0}
          aria-label="移到資料夾"
          title="移到資料夾"
        >
          <Icon name="folder" size={15} />
        </button>
        <button
          class="btn btn--icon"
          onclick={() => (confirmingBulk = true)}
          disabled={selected.length === 0}
          aria-label="刪除"
          title="刪除"
        >
          <Icon name="trash" size={15} />
        </button>
        <button class="btn btn--icon" onclick={clearSelection} aria-label="結束選取" title="結束選取（Esc）">
          <Icon name="x" size={15} />
        </button>
      {/if}
    </div>
  </div>

  {#if !session.desktop}
    <p class="records-note">
      <span class="badge badge--sample">瀏覽器預覽</span>
      <span class="field-hint">沒有 Rust 核心，只能瀏覽介面，無法生成。</span>
    </p>
  {/if}

  <div class="records-body scroll">
    {#if taskRows.length > 0}
      <ul class="list tasks" bind:this={taskListEl} aria-label="標記指示檔">
        {#each taskRows as task (task.id)}
          <li class="item" class:is-active={task.active} class:is-menu={taskMenu?.task.id === task.id}>
            {#if confirmingTask === task.id}
              {@render confirmRow(
                '移除這份指示檔和標過的內容？',
                '移除',
                () => removeTask(task.id),
                () => (confirmingTask = null),
              )}
            {:else}
              <button
                class="open"
                onclick={() => !task.active && void labelTask.open(task.id)}
                oncontextmenu={(event) => openTaskMenu(task, event, event.currentTarget)}
                onkeydown={(event) => {
                  if (event.key === 'F10' && event.shiftKey) openTaskMenu(task, event, event.currentTarget);
                }}
                aria-current={task.active ? 'true' : undefined}
                title={task.title}
              >
                <span class="item-title">
                  <Icon name={task.done ? 'circle-check' : 'list-checks'} size={13} />
                  <span class="item-title-text">{task.title}</span>
                </span>
                <span class="item-preview xsmall">{task.note}</span>
              </button>
              <button
                class="more btn btn--icon"
                onclick={(event) => openTaskMenu(task, event, event.currentTarget)}
                aria-label={`${task.title} 的更多動作`}
                aria-haspopup="menu"
                aria-expanded={taskMenu?.task.id === task.id}
                title="更多動作（也可以在列上按右鍵）"
              >
                <Icon name="more-horizontal" size={16} />
              </button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if !records.loaded && records.items.length === 0}
      <p class="empty small muted">讀取紀錄中…</p>
    {:else if records.items.length === 0 && taskRows.length > 0}
      <!-- 上面已經有指示檔可以開，不用再說還沒有譜面。 -->
    {:else if records.items.length === 0}
      <p class="empty small muted">還沒有譜面。<span class="help">按「新增」貼上 simai 或 maidata.txt，或從 Majdata、simai Wiki 搜尋匯入。</span></p>
    {:else if visible.length === 0}
      <p class="empty small muted">
        {#if hiddenHere > 0}
          這裡的紀錄都被隱藏了。<span class="help">點標籤列上畫虛線的標籤，或按「全部顯示」可以再顯示。</span>
        {:else if filtering}
          沒有符合篩選的紀錄。
        {:else if folderView === 'none'}
          所有紀錄都已放進資料夾。
        {:else}
          這個資料夾還是空的。<span class="help">可以把紀錄拖到上方的資料夾，或在紀錄上按右鍵「移到資料夾」。</span>
        {/if}
      </p>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <ul
        class="list"
        bind:this={listEl}
        onkeydown={onListKeydown}
        aria-label="譜面紀錄（Ctrl／Shift 點選可多選）"
      >
        {#each visible as record (record.id)}
          {@const active = records.activeId === record.id}
          {@const picked = multi && selectedSet.has(record.id)}
          {@const folder = folderView === 'all' ? folderName(record.folder) : undefined}
          <li
            class="item"
            class:is-active={active}
            class:is-selected={picked}
            class:is-menu={menu?.id === record.id}
            data-record-id={record.id}
            draggable={confirmingId !== record.id}
            ondragstart={(event) => onDragStart(record, event)}
            oncontextmenu={(event) => confirmingId !== record.id && openContextMenu(record, event)}
          >
            {#if confirmingId === record.id}
              {@render confirmRow('刪除這筆紀錄？', '刪除', () => remove(record), () => (confirmingId = null))}
            {:else}
              <button
                class="open"
                onkeydown={(event) => onRowKeydown(record, event)}
                onclick={(event) => onRowClick(record, event)}
                aria-current={active ? 'true' : undefined}
              >
                <span class="item-title">
                  {#if active && session.loading}
                    <Icon name="loader" size={13} spin />
                  {:else}
                    <Icon name={picked ? 'circle-check' : 'file-text'} size={13} />
                  {/if}
                  <span class="item-title-text">{recordTitle(record)}</span>
                  {#if active && session.loading}
                    <span class="sr-only">（{session.phase === 'analyzing' ? '分析中' : '載入中'}）</span>
                  {/if}
                  {#if picked}<span class="sr-only">（已選取）</span>{/if}
                </span>
                <span class="item-preview xsmall mono">
                  {recordDate(record)}
                  {#if folder}<span class="item-folder"><Icon name="folder" size={11} />{folder}</span>{/if}
                </span>
                {#if record.tags && record.tags.length > 0}
                  <span class="item-tags xsmall">
                    {#each record.tags as tag (tag)}
                      <span class="item-tag"><span class="dot" style={`background:${records.tagColor(tag)}`}></span>{tag}</span>
                    {/each}
                  </span>
                {/if}
              </button>
              <button
                class="more btn btn--icon"
                onclick={(event) => openMenuFromButton(record, event)}
                aria-label={`${recordTitle(record)} 的更多動作`}
                aria-haspopup="menu"
                aria-expanded={menu?.id === record.id}
                title="更多動作（也可以在列上按右鍵）"
              >
                <Icon name="more-horizontal" size={16} />
              </button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="records-foot">
    <button class="btn btn--ghost settings" onclick={onSettings}>
      <span class="lead"><Icon name="settings" size={16} /></span>設定
      {#if errorLog.entries.length > 0}
        <span class="spacer"></span>
        <span class="badge badge--danger" title="有尚未回報的錯誤紀錄">
          {errorLog.entries.length}<span class="sr-only"> 筆錯誤紀錄</span>
        </span>
      {/if}
    </button>
    <button class="btn btn--ghost btn--round guide" onclick={onGuide} aria-label="使用指南" title="使用指南">
      <Icon name="circle-help" size={16} />
    </button>
  </div>
</div>

{#if menu && menuRecord}
  <ContextMenu
    items={menuItems}
    x={menu.x}
    y={menu.y}
    align={menu.align}
    label={menuBulk ? `選取的 ${selected.length} 筆紀錄的動作` : `${recordTitle(menuRecord)} 的動作`}
    onSelect={selectMenu}
    onClose={closeMenu}
  />
{/if}

{#if taskMenu}
  <ContextMenu
    items={TASK_MENU}
    x={taskMenu.x}
    y={taskMenu.y}
    align={taskMenu.align}
    label={`${taskMenu.task.title} 的動作`}
    onSelect={selectTaskMenu}
    onClose={closeTaskMenu}
  />
{/if}

<OverallMemoDialog bind:record={memoRecord} />

{#if chipMenu}
  <ContextMenu
    items={chipItems}
    x={chipMenu.x}
    y={chipMenu.y}
    label={chipMenu.kind === 'folder' ? `資料夾「${chipMenu.folder.name}」的動作` : `標籤「${chipMenu.tag.name}」的動作`}
    onSelect={selectChipMenu}
    onClose={() => (chipMenu = null)}
  />
{/if}

{#if picker}
  {@const p = picker}
  <Popover
    x={p.x}
    y={p.y}
    align={p.align}
    width={p.kind === 'tag-color' ? 196 : 248}
    label={p.kind === 'tag' ? '標籤' : p.kind === 'folder' ? '移到資料夾' : p.kind === 'tag-color' ? '標籤顏色' : '名稱'}
    onClose={closePicker}
  >
    {#if p.kind === 'tag'}
      <div class="pick-head xsmall muted">{p.ids.length > 1 ? `${p.ids.length} 筆紀錄的標籤` : '標籤'}</div>
      {#if records.tags.length > 0}
        <div class="pick-list scroll" role="group" aria-label="標籤">
          {#each records.tags as tag (tag.name)}
            {@const state = tagState(p.ids, tag.name)}
            <button
              class="pick-item"
              role="menuitemcheckbox"
              aria-checked={state === 'all' ? 'true' : state === 'some' ? 'mixed' : 'false'}
              onclick={() => toggleTag(p.ids, tag.name)}
            >
              <span class="tick" class:is-some={state === 'some'}>
                {#if state === 'all'}<Icon name="check" size={12} />{/if}
              </span>
              <span class="dot" style={`background:${tag.color}`}></span>
              <span class="pick-name">{tag.name}</span>
            </button>
          {/each}
        </div>
      {/if}
      <form class="pick-form" onsubmit={submitPicker}>
        <input class="input" placeholder="新標籤，Enter 加上" bind:value={pickerText} maxlength="40" data-autofocus />
      </form>
    {:else if p.kind === 'folder'}
      {@const current = commonFolder(p.ids)}
      <div class="pick-head xsmall muted">{p.ids.length > 1 ? `將 ${p.ids.length} 筆移到` : '移到'}</div>
      <div class="pick-list scroll" role="group" aria-label="資料夾">
        <button
          class="pick-item"
          onclick={() => {
            moveIds(p.ids, null);
            closePicker();
          }}
        >
          <span class="tick">{#if current === null}<Icon name="check" size={12} />{/if}</span>
          <span class="pick-name">未分類</span>
        </button>
        {#each records.folders as folder (folder.id)}
          <button
            class="pick-item"
            onclick={() => {
              moveIds(p.ids, folder);
              closePicker();
            }}
          >
            <span class="tick">{#if current === folder.id}<Icon name="check" size={12} />{/if}</span>
            <Icon name="folder" size={12} />
            <span class="pick-name">{folder.name}</span>
          </button>
        {/each}
      </div>
      <form class="pick-form" onsubmit={submitPicker}>
        <input class="input" placeholder="新資料夾，Enter 建立並移入" bind:value={pickerText} maxlength="40" data-autofocus />
      </form>
    {:else if p.kind === 'tag-color'}
      <div class="pick-head xsmall muted">「{p.tag.name}」的顏色</div>
      <div class="swatches">
        {#each TAG_COLORS as color (color)}
          <button
            class="swatch"
            class:is-on={records.tagColor(p.tag.name) === color}
            style={`background:${color}`}
            aria-label={color}
            aria-pressed={records.tagColor(p.tag.name) === color}
            onclick={() => {
              records.setTagColor(p.tag.name, color);
              closePicker();
            }}
          ></button>
        {/each}
      </div>
    {:else}
      <form class="pick-form stack-sm" onsubmit={submitPicker}>
        <label class="field-label" for="records-name-input">
          {p.kind === 'new-folder' ? '新增資料夾' : p.kind === 'rename-folder' ? '重新命名資料夾' : '重新命名標籤'}
        </label>
        <input
          id="records-name-input"
          class="input"
          class:is-invalid={pickerError !== ''}
          bind:value={pickerText}
          maxlength="40"
          data-autofocus
        />
        {#if pickerError}<span class="xsmall error-text">{pickerError}</span>{/if}
        {#if p.kind === 'rename-tag'}
          <span class="field-hint help">改成已有的標籤名稱時，兩個標籤會合併。</span>
        {/if}
        <div class="row">
          <span class="spacer"></span>
          <button type="button" class="btn" onclick={closePicker}><Icon name="x" />取消</button>
          <button type="submit" class="btn btn--primary"><Icon name="check" />確定</button>
        </div>
      </form>
    {/if}
  </Popover>
{/if}

<style>
  /* 瀏覽器預覽提示只在沒有核心時出現，用 flex 讓清單永遠吃掉剩下的高度。 */
  .records {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .records-head {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: var(--space-2);
    border-bottom: 1px solid var(--c-border);
  }

  .records-head .btn {
    min-height: 34px;
    padding: 0 14px 0 10px;
    gap: var(--space-2);
    font-size: var(--fs-md);
  }

  /* 圖示固定佔同樣寬度，入口的文字對齊。 */
  .lead {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
  }

  .lead--disc {
    color: var(--c-text);
    background: var(--c-control-hover);
    border-radius: 999px;
  }

  /* 標題列與選取工具列互換：兩者高度相同（--swap-h），同時以相同曲線改變高度，
     總高度不變，清單不會跳動；內容另外淡入淡出並略為位移。 */
  .records {
    --swap-h: 38px;
    --swap-ease: cubic-bezier(0.3, 0.7, 0.2, 1);
  }

  .swap {
    flex: none;
    height: var(--swap-h);
    overflow: hidden;
    transition: height 260ms var(--swap-ease);
  }

  .swap.is-shut {
    height: 0;
  }

  .swap > * {
    transition:
      opacity 180ms ease 60ms,
      transform 260ms var(--swap-ease);
  }

  .swap.is-shut > * {
    opacity: 0;
    transition:
      opacity 120ms ease,
      transform 260ms var(--swap-ease);
  }

  .swap--title.is-shut > * {
    transform: translateY(-10px);
  }

  .swap--bar.is-shut > * {
    transform: translateY(8px);
  }

  @media (prefers-reduced-motion: reduce) {
    .swap,
    .swap > * {
      transition: none;
    }
  }

  .records-title {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    height: var(--swap-h);
    padding: 0 var(--space-3) var(--space-2);
    font-size: var(--fs-sm);
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--c-text-dim);
  }

  .tools {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: 0 var(--space-2) var(--space-2);
  }

  /* 資料夾與標籤：可換行的小膠囊，太多時限制高度自己捲動。 */
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    max-height: 84px;
    overflow-y: auto;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 100%;
    min-height: 24px;
    padding: 0 10px;
    font-size: var(--fs-xs);
    color: var(--c-text-dim);
    background: var(--c-control);
    border: 1px solid transparent;
    border-radius: 999px;
    cursor: pointer;
    transition:
      background-color 120ms ease,
      color 120ms ease;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .chip:hover {
    color: var(--c-text);
    background: var(--c-control-hover);
  }

  /* 選中的資料夾或標籤篩選：反白。 */
  .chip.is-on {
    color: var(--c-on-invert);
    background: var(--c-invert-bg);
  }

  .chip.is-on .chip-count {
    color: inherit;
  }

  .chip.is-drop {
    border-color: var(--c-focus);
    color: var(--c-text-strong);
  }

  /* 隱藏的標籤：虛線外框、不填底，和篩選中的反白區分開。 */
  .chip.is-hidden {
    color: var(--c-text-dim);
    background: transparent;
    border-style: dashed;
    border-color: var(--c-border-strong);
  }

  .chip.is-hidden:hover {
    color: var(--c-text);
    background: var(--c-control);
  }

  .chip.is-hidden.is-drop {
    border-color: var(--c-focus);
  }

  .hidden-row {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding: 0 var(--space-1);
  }

  .hidden-row .chip {
    margin-left: auto;
  }

  .chip--icon {
    padding: 0 var(--space-1);
    min-width: 24px;
    justify-content: center;
  }

  .chip :global(svg) {
    flex: none;
  }

  .chip-count {
    font-family: var(--font-mono);
    color: var(--c-text-dim);
  }

  .dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 999px;
  }

  .filter-row {
    display: flex;
    gap: var(--space-1);
  }

  .filter {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1 1 auto;
    min-width: 0;
    height: 32px;
    padding: 0 8px 0 12px;
    color: var(--c-text-dim);
    background: var(--c-control);
    border: 1px solid transparent;
    border-radius: var(--radius-pill);
    transition: border-color 120ms ease;
  }

  .filter:hover {
    border-color: var(--c-border-strong);
  }

  .filter:focus-within {
    border-color: var(--c-primary);
  }

  .filter-input {
    min-width: 0;
    height: 100%;
    padding: 0;
    font-size: var(--fs-sm);
    color: var(--c-text);
    background: none;
    border: none;
    outline: none;
  }

  .filter-input {
    flex: 1 1 auto;
  }

  /* 排序只顯示圖示＋目前選項，窄欄時縮短。 */
  .sort {
    display: flex;
    flex: 0 1 auto;
    max-width: 136px;
    min-width: 0;
  }

  .sort :global(.dropdown),
  .sort :global(.trigger) {
    width: 100%;
  }

  .filter-clear {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 18px;
    height: 18px;
    padding: 0;
    color: var(--c-text-dim);
    background: none;
    border: none;
    border-radius: var(--radius-pill);
    cursor: pointer;
  }

  .filter-clear:hover {
    color: var(--c-text);
    background: var(--c-control-hover);
  }

  /* 已經有自己的清除按鈕，隱藏瀏覽器內建的。 */
  .filter-input::-webkit-search-cancel-button {
    display: none;
  }

  .selection {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    height: calc(var(--swap-h) - var(--space-2));
    margin: 0 var(--space-2) var(--space-2);
    padding: 0 var(--space-1) 0 14px;
    background: var(--c-control);
    border-radius: var(--radius-pill);
  }

  .selection .btn {
    min-height: 26px;
  }

  .selection .btn--icon {
    min-width: 26px;
    padding: 0;
    background: none;
    border-color: transparent;
  }

  .selection .btn--icon:hover:not(:disabled) {
    background: var(--c-control-hover);
  }

  .records-note {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
    padding: 0 var(--space-3) var(--space-2);
  }

  .records-body {
    flex: 1 1 auto;
    min-height: 0;
  }

  .empty {
    padding: var(--space-2) var(--space-3);
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0 var(--space-2) var(--space-3);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  /* 標記指示檔和下面的譜面紀錄之間一條分隔線。 */
  .tasks {
    margin-bottom: var(--space-2);
    padding-bottom: var(--space-2);
    border-bottom: 1px solid var(--c-border);
  }

  .item {
    position: relative;
    display: flex;
    align-items: stretch;
    border-radius: var(--radius-item);
    transition: background-color 120ms ease;
  }

  .item:hover,
  .item:focus-within {
    background: var(--c-control);
  }

  .item.is-active {
    background: var(--c-control-hover);
  }

  .item.is-selected {
    background: var(--c-control-hover);
  }

  .open {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1 1 auto;
    min-width: 0;
    padding: var(--space-2) 36px var(--space-2) 14px;
    text-align: left;
    background: none;
    border: 1px solid transparent;
    border-radius: var(--radius-item);
    cursor: pointer;
  }

  .item.is-selected .open {
    border-color: var(--c-primary);
  }

  .item-title {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--fs-sm);
    font-weight: 600;
    color: var(--c-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .item-title :global(svg) {
    flex: none;
  }

  .item.is-selected .item-title :global(svg) {
    color: var(--c-primary);
  }

  .item-title-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .item.is-active .item-title {
    color: var(--c-text-strong);
  }

  .item-preview {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-left: 21px;
    color: var(--c-text-dim);
    overflow: hidden;
    white-space: nowrap;
  }

  .item-folder {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    font-family: var(--font-sans);
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .item-folder :global(svg) {
    flex: none;
  }

  .item-tags {
    display: flex;
    flex-wrap: wrap;
    gap: 2px var(--space-2);
    padding-left: 21px;
    color: var(--c-text-dim);
  }

  .item-tag {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  /* 更多動作鈕平常隱藏；滑過、鍵盤聚焦或選單開著時一定看得到。 */
  .more {
    position: absolute;
    top: var(--space-1);
    right: var(--space-1);
    min-height: 28px;
    min-width: 28px;
    padding: 0;
    visibility: hidden;
    background: none;
    border-color: transparent;
    color: var(--c-text-dim);
  }

  .item:hover .more,
  .item:focus-within .more,
  .item.is-menu .more {
    visibility: visible;
  }

  .item.is-menu {
    background: var(--c-control);
  }

  .more:hover:not(:disabled),
  .item.is-menu .more {
    color: var(--c-text);
    background: var(--c-control-hover);
  }

  /* 底部入口：「設定」吃掉剩下的寬度，右邊一顆只有圖示的「使用指南」。
     左欄最窄 180px，兩顆帶字的鈕並排放不下。 */
  .records-foot {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-2);
    border-top: 1px solid var(--c-border);
  }

  .records-foot .btn {
    min-height: 34px;
    padding: 0 var(--space-2);
    gap: var(--space-3);
    font-size: var(--fs-md);
  }

  .records-foot .settings {
    flex: 1 1 auto;
    min-width: 0;
  }

  /* 圓形圖示鈕和「設定」同高（34px），外觀照 ghost：平時透明、hover 才出底。 */
  .records-foot .guide {
    flex: none;
    width: 34px;
    min-width: 34px;
    padding: 0;
    justify-content: center;
    color: var(--c-text-dim);
    background: transparent;
  }

  .records-foot .guide:hover:not(:disabled) {
    color: var(--c-text);
    background: var(--c-control);
  }

  .confirm {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2);
    background: var(--c-danger-bg);
    border: 1px solid color-mix(in srgb, var(--c-danger) 45%, var(--c-panel));
    border-radius: var(--radius-item);
  }

  /* ---- 浮動面板內容 ---- */

  .pick-head {
    padding: var(--space-1) var(--space-2);
  }

  .pick-list {
    display: flex;
    flex-direction: column;
    min-height: 0;
    max-height: 240px;
  }

  .pick-item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 30px;
    padding: 0 var(--space-2);
    font-size: var(--fs-sm);
    color: var(--c-text);
    text-align: left;
    background: none;
    border: none;
    border-radius: var(--radius-pill);
    cursor: pointer;
  }

  .pick-item:hover,
  .pick-item:focus-visible {
    background: var(--c-control);
  }

  .pick-item:focus-visible {
    outline-offset: -2px;
  }

  .pick-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tick {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 14px;
    height: 14px;
    color: var(--c-text-strong);
    border: 1px solid var(--c-border-strong);
    border-radius: var(--radius-sm);
  }

  /* 部分選取的紀錄有這個標籤：中間一條短線。 */
  .tick.is-some::after {
    content: '';
    width: 8px;
    height: 2px;
    background: var(--c-text);
  }

  .pick-form {
    padding: var(--space-1);
    border-top: 1px solid var(--c-border);
    margin-top: var(--space-1);
  }

  .pick-form:first-child {
    border-top: none;
    margin-top: 0;
  }

  .pick-form .input {
    min-height: 30px;
    padding: 0 12px;
  }

  .error-text {
    color: var(--c-danger);
  }

  .swatches {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: var(--space-2);
    padding: var(--space-2);
  }

  .swatch {
    aspect-ratio: 1;
    border: 2px solid var(--c-control);
    border-radius: 999px;
    cursor: pointer;
  }

  .swatch.is-on {
    box-shadow: 0 0 0 2px var(--c-text);
  }
</style>
