<script lang="ts">
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
  import { untrack } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";

  interface MediaCard {
    id: number;
    path: string;
    filename: string;
    duration: number;
    lrf: boolean;
    thumbs: string[];
  }
  interface Progress {
    done: number;
    total: number;
    filename: string;
  }
  interface ExportReport {
    ok: number;
    failed: string[];
    outputDir: string;
  }
  interface ExportRow {
    id: number;
    mediaFilename: string;
    centerT: number;
    windowW: number;
    exportPath: string;
    createdAt: number;
  }
  interface Settings {
    srcDir: string;
    exportDir: string;
    windowW: number;
    jitter: number;
    byLength: boolean;
    maxN: number;
    skipBlack: boolean;
    findSharpest: boolean;
  }
  interface LogLine {
    id: number;
    t: string;
    msg: string;
    kind: "info" | "ok" | "warn" | "err";
  }
  interface Flag {
    id: string;
    center_t: number;
    start_t: number;
    end_t: number;
    cover_from: string;
    jitter_applied: number;
    marked_junk: boolean;
  }
  interface FlaggedMedia {
    path: string;
    filename: string;
    duration: number;
    flags: Flag[];
  }
  interface MediaProbe {
    duration: number;
    fps: number;
    width: number;
    height: number;
    lrfPath: string | null;
  }
  interface PickerMedia {
    path: string;
    filename: string;
    duration: number;
    fps: number;
    lrfPath: string | null;
    thumbs: string[];
  }
  interface GalleryItem {
    src: string;
    filename: string;
    flag: Flag;
    thumb: string | null;
    selected: boolean;
  }

  type View = "quick" | "picker" | "gallery" | "records" | "logs" | "settings";

  let view = $state<View>("quick");
  let settings = $state<Settings | null>(null);
  let draft = $state<Settings | null>(null);
  let saved = $state(false);
  let cards = $state<MediaCard[]>([]);
  let scanning = $state(false);
  let scanProgress = $state<Progress>({ done: 0, total: 0, filename: "" });
  let exporting = $state(false);
  let progress = $state<Progress>({ done: 0, total: 0, filename: "" });
  let report = $state<ExportReport | null>(null);
  let exports = $state<ExportRow[]>([]);
  let errMsg = $state("");
  let lastScanned = $state("");
  let flagCounts = $state<Record<string, number>>({});

  // —— 人工精选(M3)——
  let pickerOpen = $state(false);
  let pm = $state<PickerMedia | null>(null);
  let flags = $state<Flag[]>([]);
  let selId = $state<string | null>(null);
  let pxPerSec = $state(60);
  let curTime = $state(0);
  let playing = $state(false);
  let videoEl = $state<HTMLVideoElement | null>(null);
  let trackEl = $state<HTMLDivElement | null>(null);
  let undoStack: Flag[][] = [];
  let redoStack: Flag[][] = [];
  let saveTimer: ReturnType<typeof setTimeout> | null = null;

  // —— 画廊(Screen C,M4)——
  let galleryItems = $state<GalleryItem[]>([]);
  let galleryLabel = $state("");
  let galleryBusy = $state(false);

  let log = $state<LogLine[]>([]);
  let logSeq = 0;
  let logBody = $state<HTMLDivElement | null>(null);

  function appendLog(msg: string, kind: LogLine["kind"] = "info") {
    const t = new Date().toLocaleTimeString("zh-CN", { hour12: false });
    log = [...log.slice(-999), { id: ++logSeq, t, msg, kind }];
  }

  function clearLog() {
    log = [];
  }

  // 日志页打开且有新行时,滚到最新
  $effect(() => {
    if (view === "logs" && logBody) logBody.scrollTop = logBody.scrollHeight;
  });

  $effect(() => {
    const un = listen<Progress>("export-progress", (e) => {
      progress = e.payload;
      appendLog(`导出 ${e.payload.done}/${e.payload.total} · ${e.payload.filename}`);
    });
    const un2 = listen<Progress>("scan-progress", (e) => {
      scanProgress = e.payload;
      appendLog(`整理 ${e.payload.done}/${e.payload.total} · ${e.payload.filename}`);
    });
    const un3 = listen<string>("scan-warning", (e) => {
      appendLog(e.payload, "err");
    });
    const un4 = listen<{ path: string; thumbs: string[] }>("thumb-ready", (e) => {
      const { path, thumbs } = e.payload;
      cards = cards.map((m) => (m.path === path ? { ...m, thumbs } : m));
    });
    return () => {
      un.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
      un4.then((f) => f());
    };
  });

  // 启动即载入设置
  $effect(() => {
    invoke<Settings>("get_settings")
      .then((s) => {
        settings = s;
        appendLog("ToLive 已启动");
      })
      .catch((e) => {
        errMsg = String(e);
        appendLog(String(e), "err");
      });
  });

  // 源目录变化(含启动恢复)→ 自动整理素材库;导出不依赖这一步
  $effect(() => {
    const dir = settings?.srcDir ?? "";
    if (dir && dir !== lastScanned) {
      lastScanned = dir;
      doScan();
    }
  });

  // 进入「导出记录」页时拉取
  $effect(() => {
    if (view === "records") {
      loadExports();
    }
  });

  // 进入「设置」页时,以已保存值为草稿
  $effect(() => {
    if (view === "settings" && settings) {
      draft = { ...settings };
      saved = false;
    }
  });

  async function pickDir(which: "src" | "out") {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir !== "string" || !settings) return;
    const next = { ...settings, [which === "src" ? "srcDir" : "exportDir"]: dir };
    try {
      settings = await invoke<Settings>("save_settings", { settings: next });
      appendLog(`${which === "src" ? "源目录" : "导出目录"}:${dir}`);
    } catch (e) {
      errMsg = String(e);
      appendLog(String(e), "err");
    }
  }

  async function doScan() {
    const dir = settings?.srcDir;
    if (!dir) return;
    errMsg = "";
    report = null;
    cards = [];
    scanning = true;
    scanProgress = { done: 0, total: 0, filename: "" };
    try {
      cards = await invoke<MediaCard[]>("scan_dir", { dir });
      appendLog(`素材库就绪:${cards.length} 个视频`, "ok");
      // 后台补缩略条(D18):不阻塞扫描完成,更不阻塞导出
      invoke<number>("generate_thumbs", { dir })
        .then((n) => {
          if (n > 0) appendLog(`缩略条已补齐:${n} 个`, "ok");
        })
        .catch((e) => appendLog(String(e), "err"));
    } catch (e) {
      errMsg = String(e);
      appendLog(String(e), "err");
    }
    scanning = false;
  }

  async function doExport() {
    errMsg = "";
    report = null;
    exporting = true;
    progress = { done: 0, total: 0, filename: "" };
    appendLog("开始导出…");
    try {
      report = await invoke<ExportReport>("export_quick");
      const kind = report.failed.length > 0 ? "warn" : "ok";
      appendLog(`导出完成:成功 ${report.ok} · 失败 ${report.failed.length}`, kind);
      for (const f of report.failed) appendLog(f, "err");
    } catch (e) {
      errMsg = String(e);
      appendLog(String(e), "err");
    }
    exporting = false;
  }

  async function openOutput() {
    if (report) await invoke("open_dir", { dir: report.outputDir });
  }

  async function loadExports() {
    try {
      exports = await invoke<ExportRow[]>("recent_exports", { limit: 50 });
    } catch (e) {
      errMsg = String(e);
    }
  }

  async function saveSettings() {
    if (!draft) return;
    try {
      settings = await invoke<Settings>("save_settings", { settings: draft });
      draft = { ...settings };
      saved = true;
      errMsg = "";
      appendLog("设置已保存,立即生效");
    } catch (e) {
      errMsg = String(e);
      appendLog(String(e), "err");
    }
  }

  async function resetSettings() {
    try {
      settings = await invoke<Settings>("reset_settings");
      draft = { ...settings };
      saved = true;
      appendLog("已恢复出厂默认", "warn");
    } catch (e) {
      errMsg = String(e);
    }
  }

  // —— 人工精选(M3):时间轴打点 ——

  const winW = $derived(Math.min(settings?.windowW ?? 3, pm?.duration ?? 3));

  function winOf(center: number): { start: number; end: number } {
    const T = pm?.duration ?? 0;
    const W = Math.min(settings?.windowW ?? 3, T);
    const start = Math.min(Math.max(center - W / 2, 0), Math.max(T - W, 0));
    return { start, end: start + W };
  }

  async function openPicker(m: MediaCard) {
    try {
      const probe = await invoke<MediaProbe>("probe_media", { src: m.path });
      pm = {
        path: m.path,
        filename: m.filename,
        duration: probe.duration,
        fps: probe.fps,
        lrfPath: probe.lrfPath,
        thumbs: m.thumbs,
      };
      flags = await invoke<Flag[]>("load_flags", { src: m.path });
      selId = null;
      undoStack = [];
      redoStack = [];
      curTime = 0;
      playing = false;
      pxPerSec = Math.max(40, Math.min(600, 900 / Math.max(pm.duration, 0.1)));
      pickerOpen = true;
      view = "picker";
      appendLog(`进入精选:${m.filename}(已有旗标 ${flags.length})`);
    } catch (e) {
      errMsg = String(e);
      appendLog(String(e), "err");
    }
  }

  function closePicker() {
    if (saveTimer) clearTimeout(saveTimer);
    invoke("save_flags", { src: pm?.path, flags }).catch(() => {});
    pickerOpen = false;
    pm = null;
  }

  function pushUndo() {
    undoStack.push(flags.map((f) => ({ ...f })));
    if (undoStack.length > 100) undoStack.shift();
    redoStack = [];
  }

  function scheduleSave() {
    if (!pm) return;
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      invoke("save_flags", { src: pm!.path, flags }).catch((e) =>
        appendLog(String(e), "err"),
      );
    }, 250);
  }

  function commit(next: Flag[]) {
    flags = next;
    scheduleSave();
  }

  function addFlagAt(t: number) {
    if (!pm) return;
    const T = pm.duration;
    const W = Math.min(settings?.windowW ?? 3, T);
    const c = Math.min(Math.max(t, W / 2), Math.max(T - W / 2, W / 2));
    pushUndo();
    const w = winOf(c);
    const f: Flag = {
      id: `f${Date.now()}${Math.floor(Math.random() * 1000)}`,
      center_t: c,
      start_t: w.start,
      end_t: w.end,
      cover_from: "center",
      jitter_applied: 0,
      marked_junk: false,
    };
    commit([...flags, f]);
    selId = f.id;
    seekTo(c);
    appendLog(`落旗 @ ${c.toFixed(3)}s`);
  }

  function moveFlagTo(id: string, center: number) {
    const T = pm?.duration ?? 0;
    const W = Math.min(settings?.windowW ?? 3, T);
    const c = Math.min(Math.max(center, W / 2), Math.max(T - W / 2, W / 2));
    commit(
      flags.map((f) => {
        if (f.id !== id) return f;
        const w = winOf(c);
        return { ...f, center_t: c, start_t: w.start, end_t: w.end };
      }),
    );
  }

  function delFlag(id: string) {
    pushUndo();
    commit(flags.filter((f) => f.id !== id));
    if (selId === id) selId = null;
  }

  function toggleJunk(id: string) {
    pushUndo();
    commit(flags.map((f) => (f.id === id ? { ...f, marked_junk: !f.marked_junk } : f)));
  }

  function nudgeSel(delta: number) {
    if (!selId) return;
    const f = flags.find((x) => x.id === selId);
    if (f) moveFlagTo(f.id, f.center_t + delta);
  }

  function undoPicker() {
    if (!undoStack.length) return;
    redoStack.push(flags.map((f) => ({ ...f })));
    flags = undoStack.pop()!;
    selId = null;
    scheduleSave();
  }

  function redoPicker() {
    if (!redoStack.length) return;
    undoStack.push(flags.map((f) => ({ ...f })));
    flags = redoStack.pop()!;
    selId = null;
    scheduleSave();
  }

  function seekTo(t: number) {
    const T = pm?.duration ?? 0;
    const c = Math.min(Math.max(t, 0), T);
    curTime = c;
    if (videoEl) videoEl.currentTime = c;
  }

  function togglePlay() {
    if (!videoEl) return;
    if (videoEl.paused) videoEl.play().catch(() => {});
    else videoEl.pause();
  }

  function onTrackClick(e: MouseEvent) {
    if (!trackEl || !pm) return;
    const rect = trackEl.getBoundingClientRect();
    const t = (e.clientX - rect.left) / pxPerSec;
    seekTo(t);
    addFlagAt(t);
  }

  let dragId: string | null = null;

  function startDrag(e: MouseEvent, id: string) {
    e.stopPropagation();
    e.preventDefault();
    selId = id;
    dragId = id;
    pushUndo();
    const move = (ev: MouseEvent) => {
      if (!dragId || !trackEl) return;
      const rect = trackEl.getBoundingClientRect();
      moveFlagTo(dragId, (ev.clientX - rect.left) / pxPerSec);
    };
    const up = () => {
      dragId = null;
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  function onWheel(e: WheelEvent) {
    if (!pm) return;
    e.preventDefault();
    pxPerSec = Math.min(600, Math.max(8, pxPerSec * (e.deltaY < 0 ? 1.2 : 1 / 1.2)));
  }

  function handleKey(e: KeyboardEvent) {
    if (view !== "picker" || !pm) return;
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA") return;
    const fps = pm.fps || 24;
    if (e.key === " ") {
      e.preventDefault();
      togglePlay();
    } else if (e.key === "j" || e.key === "J") {
      videoEl?.pause();
      seekTo(curTime - 1 / fps);
    } else if (e.key === "k" || e.key === "K") {
      videoEl?.pause();
    } else if (e.key === "l" || e.key === "L") {
      videoEl?.pause();
      seekTo(curTime + 1 / fps);
    } else if (e.key === "m" && !e.shiftKey) {
      addFlagAt(curTime);
    } else if (e.key === "f" || e.key === "F") {
      e.preventDefault();
      if (selId) doSharpest(selId);
    } else if (e.key === "M") {
      if (selId) toggleJunk(selId);
    } else if (e.key === "Delete" || e.key === "Backspace") {
      if (selId) delFlag(selId);
    } else if (e.key === "ArrowLeft" && selId) {
      e.preventDefault();
      nudgeSel(e.altKey ? -0.5 : -0.1);
    } else if (e.key === "ArrowRight" && selId) {
      e.preventDefault();
      nudgeSel(e.altKey ? 0.5 : 0.1);
    } else if (e.key === "z" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      undoPicker();
    } else if (e.key === "y" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      redoPicker();
    } else if (e.key === "Escape") {
      closePicker();
    }
  }

  $effect(() => {
    const h = (e: KeyboardEvent) => untrack(() => handleKey(e));
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  });

  // 播放中用 rAF 刷新播放头
  $effect(() => {
    if (!playing) return;
    let raf = 0;
    const tick = () => {
      if (videoEl) curTime = videoEl.currentTime;
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  });

  async function refreshFlagCounts() {
    const dir = settings?.srcDir;
    if (!dir) return;
    try {
      const list = await invoke<FlaggedMedia[]>("all_flags", { dir });
      const map: Record<string, number> = {};
      for (const m of list) map[m.path] = m.flags.length;
      flagCounts = map;
    } catch (e) {
      appendLog(String(e), "err");
    }
  }

  // 回到快速页 / 扫描结束后刷新旗标计数
  $effect(() => {
    if (view === "quick" && settings?.srcDir && !scanning) {
      refreshFlagCounts();
    }
  });

  function openCurrentGallery() {
    if (!pm) return;
    openGallery(
      [
        {
          src: pm.path,
          filename: pm.filename,
          duration: pm.duration,
          flags,
          thumbs: pm.thumbs,
        },
      ],
      "本片旗标",
    );
  }

  async function exportAllFlags() {
    const dir = settings?.srcDir;
    if (!dir) return;
    try {
      const list = await invoke<FlaggedMedia[]>("all_flags", { dir });
      openGallery(
        list.map((m) => ({
          src: m.path,
          filename: m.filename,
          duration: m.duration,
          flags: m.flags,
          thumbs: [] as string[],
        })),
        "全部旗标",
      );
    } catch (e) {
      appendLog(String(e), "err");
    }
  }

  // —— 画廊(Screen C,M4):精选批量导出的强制预审 ——

  function nearestThumb(duration: number, thumbs: string[], center: number): string | null {
    if (!thumbs.length) return null;
    const i = Math.min(
      thumbs.length - 1,
      Math.max(0, Math.round((center / Math.max(duration, 0.1)) * thumbs.length)),
    );
    return thumbs[i] ?? null;
  }

  function openGallery(
    list: {
      src: string;
      filename: string;
      duration: number;
      flags: Flag[];
      thumbs?: string[];
    }[],
    label: string,
  ) {
    const items: GalleryItem[] = list.flatMap((m) =>
      m.flags
        .filter((f) => !f.marked_junk)
        .map((f) => ({
          src: m.src,
          filename: m.filename,
          flag: f,
          thumb: nearestThumb(m.duration, m.thumbs ?? [], f.center_t),
          selected: true,
        })),
    );
    if (!items.length) {
      appendLog("没有可导出的旗标(标废已跳过)", "warn");
      return;
    }
    galleryItems = items;
    galleryLabel = label;
    view = "gallery";
    appendLog(`${label}:进入画廊预览 ${items.length} 张`);
  }

  const selectedCount = $derived(galleryItems.filter((g) => g.selected).length);

  function toggleGalleryAll() {
    const allOn = galleryItems.every((g) => g.selected);
    galleryItems = galleryItems.map((g) => ({ ...g, selected: !allOn }));
  }

  function removeGallerySelected() {
    galleryItems = galleryItems.filter((g) => !g.selected);
  }

  async function confirmGalleryExport() {
    const items = galleryItems.filter((g) => g.selected);
    if (!items.length || galleryBusy) return;
    galleryBusy = true;
    appendLog(`画廊确认:开始导出 ${items.length} 张…`);
    let ok = 0;
    for (const g of items) {
      try {
        const p = await invoke<string>("export_cliplet", {
          src: g.src,
          center: g.flag.center_t,
          start: g.flag.start_t,
          end: g.flag.end_t,
          mode: 1,
        });
        ok++;
        appendLog(`✓ ${p}`, "ok");
      } catch (e) {
        appendLog(String(e), "err");
      }
    }
    appendLog(
      `画廊导出完成:成功 ${ok} · 失败 ${items.length - ok}`,
      items.length - ok > 0 ? "warn" : "ok",
    );
    galleryItems = galleryItems.filter((g) => !g.selected);
    galleryBusy = false;
  }

  async function doSharpest(id: string) {
    const f = flags.find((x) => x.id === id);
    if (!f || !pm) return;
    const radius = 1.5; // 精选模式 ±1.5s(PRD §6.4)
    appendLog(`⚡ 寻清晰帧:以 ${f.center_t.toFixed(3)}s 为中心 ±${radius}s 采样…`);
    try {
      const [nc, v] = await invoke<[number, number]>("find_sharpest", {
        src: pm.path,
        center: f.center_t,
        radius,
      });
      pushUndo();
      const w = winOf(nc);
      commit(
        flags.map((x) =>
          x.id === id
            ? { ...x, center_t: nc, start_t: w.start, end_t: w.end, cover_from: "sharpest" }
            : x,
        ),
      );
      seekTo(nc);
      appendLog(`⚡ 峰值方差 ${v.toFixed(0)} → 中心 ${nc.toFixed(3)}s`);
    } catch (e) {
      appendLog(String(e), "err");
    }
  }

  const flaggedSum = $derived(
    Object.values(flagCounts).reduce((a, b) => a + b, 0),
  );
  const flaggedMediaCount = $derived(
    Object.values(flagCounts).filter((n) => n > 0).length,
  );

  const pct = $derived(
    progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0,
  );
  const statusText = $derived.by(() => {
    if (exporting) return `导出中 ${progress.done}/${progress.total} · ${pct}%`;
    if (scanning) return `整理素材库 ${scanProgress.done}/${scanProgress.total}…`;
    const s = settings;
    if (!s?.srcDir) return "先选择源目录";
    const strat = s.byLength ? `按长度递增(封顶 ${s.maxN})` : "固定 3 张";
    return `${cards.length} 个素材 · 窗宽 ${s.windowW.toFixed(1)}s · Δ${s.jitter.toFixed(1)} · ${strat}`;
  });
</script>

<div class="shell">
  <aside>
    <nav>
      <button class="nav-item" class:active={view === "quick"} onclick={() => (view = "quick")}>
        <span class="ico">⚡</span> 快速模式
      </button>
      <button class="nav-item" class:active={view === "picker"} onclick={() => (view = "picker")}>
        <span class="ico">🎯</span> 人工精选
      </button>
      <button
        class="nav-item"
        class:active={view === "records"}
        onclick={() => (view = "records")}
      >
        <span class="ico">🗂</span> 导出记录
      </button>
      <button class="nav-item" class:active={view === "logs"} onclick={() => (view = "logs")}>
        <span class="ico">📜</span> 日志
      </button>
      <button
        class="nav-item"
        class:active={view === "settings"}
        onclick={() => (view = "settings")}
      >
        <span class="ico">⚙</span> 设置
      </button>
    </nav>

    <div class="foot">
      <div class="ver">v0.1.0</div>
      <div class="sub">vivo 同名配对 · D13</div>
    </div>
  </aside>

  <main>
    <div class="scroll">
      {#if view === "quick"}
        <div class="page-head">
          <h1>快速模式</h1>
        </div>

        <div class="row dir">
          <label>源目录</label>
          <input
            readonly
            placeholder="选择含 DJI 视频的文件夹"
            value={settings?.srcDir ?? ""}
          />
          <button onclick={() => pickDir("src")}>选择…</button>
        </div>
        {#if scanning}
          <progress max={scanProgress.total || 1} value={scanProgress.done}></progress>
          <div class="hint mono">{scanProgress.filename}</div>
        {/if}
        {#if settings && settings.srcDir && !settings.exportDir}
          <div class="hint">⚠ 尚未设置导出目录——在「设置」中选择一次即可</div>
        {/if}

          {#if cards.length > 0}
            <div class="libhead">
              <h2 class="sect">素材库({cards.length})</h2>
              <span class="grow"></span>
              {#if flaggedSum > 0}
                <span class="hint">⚑ {flaggedSum} 个旗标 · 跨 {flaggedMediaCount} 视频</span>
                <button onclick={exportAllFlags}>批量导出旗标</button>
              {/if}
            </div>
            <div class="grid">
              {#each cards as m (m.path)}
                <div class="filmcard">
                  <div class="strip">
                    {#each m.thumbs as t (t)}
                      <img src={convertFileSrc(t)} loading="lazy" alt="" draggable="false" />
                    {/each}
                  </div>
                  <div class="meta">
                    <span class="fname" title={m.path}>{m.filename}</span>
                    {#if flagCounts[m.path]}
                      <span class="badge">⚑{flagCounts[m.path]}</span>
                    {/if}
                    <span class="badge">{m.duration.toFixed(1)}s</span>
                    {#if m.lrf}<span class="badge dim">LRF</span>{/if}
                    <button class="mini" onclick={() => openPicker(m)}>精选</button>
                  </div>
                </div>
              {/each}
            </div>
          {/if}

        {#if errMsg}
          <div class="card error">⚠ {errMsg}</div>
        {/if}

        {#if report}
          <section class="card">
            <h2>
              {#if report.failed.length === 0}
                <span class="strong">✓</span> {report.ok} 张导出成功{:else}
                <span class="dim">⚠</span> {report.ok} 张成功 · {report.failed.length} 张失败{/if}
            </h2>
            {#if report.failed.length > 0}
              <ul class="samples">
                {#each report.failed as f (f)}
                  <li class="bad">{f}</li>
                {/each}
              </ul>
            {/if}
            <div class="row">
              <button class="primary" onclick={openOutput}>打开导出目录</button>
            </div>
          </section>
        {/if}
      {:else if view === "picker"}
        {#if pickerOpen && pm}
          <div class="page-head pickhead">
            <button onclick={closePicker}>← 返回</button>
            <h1 class="phtitle">{pm.filename}</h1>
            <span class="badge">{pm.duration.toFixed(1)}s</span>
            <span class="badge dim">{pm.fps.toFixed(2)}fps</span>
            {#if pm.lrfPath}<span class="badge dim">LRF 预览</span>{/if}
            <span class="grow"></span>
            <button onclick={undoPicker} disabled={!undoStack.length}>撤销</button>
            <button onclick={redoPicker} disabled={!redoStack.length}>重做</button>
            <button onclick={() => selId && doSharpest(selId)} disabled={!selId}>⚡ 寻清晰</button>
            <button class="primary" onclick={openCurrentGallery}>
              导出本片旗标({flags.filter((f) => !f.marked_junk).length})
            </button>
          </div>

          <div class="videobox">
            <video
              bind:this={videoEl}
              src={convertFileSrc(pm.lrfPath ?? pm.path)}
              onplay={() => (playing = true)}
              onpause={() => (playing = false)}
            ></video>
            <div class="vtime mono">
              {curTime.toFixed(3)} / {pm.duration.toFixed(3)}s
            </div>
          </div>

          <div class="hint tlhint">
            点击轨道落旗(M)· 拖旗挪位 · 滚轮缩放 · Space 播放 · J/K/L 逐帧 · Delete 删旗 ·
            Shift+←/→ ±0.1s(Alt ±0.5s)· Ctrl+Z 撤销 · Esc 返回
          </div>
          <div class="tl-wrap">
            <div
              class="track"
              bind:this={trackEl}
              style={`width:${pm.duration * pxPerSec}px`}
              onclick={onTrackClick}
              onwheel={onWheel}
            >
              <div class="strip">
                {#each pm.thumbs as t, i (i)}
                  <img
                    src={convertFileSrc(t)}
                    style={`width:${(pm.duration / pm.thumbs.length) * pxPerSec}px`}
                    alt=""
                    draggable="false"
                  />
                {/each}
              </div>
              {#each flags as f (f.id)}
                <div
                  class="twin {selId === f.id ? 'sel' : ''}"
                  class:junk={f.marked_junk}
                  style={`left:${f.start_t * pxPerSec}px;width:${Math.max((f.end_t - f.start_t) * pxPerSec, 2)}px`}
                ></div>
              {/each}
              {#each flags as f (f.id)}
                <div
                  class="flagmark {selId === f.id ? 'sel' : ''}"
                  class:junk={f.marked_junk}
                  style={`left:${f.center_t * pxPerSec}px`}
                  onmousedown={(e) => startDrag(e, f.id)}
                  onclick={(e) => {
                    e.stopPropagation();
                    selId = f.id;
                    seekTo(f.center_t);
                  }}
                  title={f.center_t.toFixed(3)}
                >
                  🚩
                </div>
              {/each}
              <div class="playhead" style={`left:${curTime * pxPerSec}px`}></div>
            </div>
          </div>

          <div class="flist">
            {#if flags.length === 0}
              <div class="hint">还没有旗标——点击时间轴或按 M 在当前时刻落旗;导出时标废自动跳过。</div>
            {:else}
              {#each flags as f, i (f.id)}
                <div
                  class="frow {selId === f.id ? 'sel' : ''}"
                  class:junk={f.marked_junk}
                  onclick={() => {
                    selId = f.id;
                    seekTo(f.center_t);
                  }}
                >
                  <span class="fidx">#{i + 1}</span>
                  <span class="mono">
                    T{f.center_t.toFixed(3)} · {f.start_t.toFixed(2)}–{f.end_t.toFixed(2)}s
                  </span>
                  <span class="grow"></span>
                  <button
                    class="mini"
                    onclick={(e) => {
                      e.stopPropagation();
                      toggleJunk(f.id);
                    }}
                  >
                    {f.marked_junk ? "取消标废" : "标废"}
                  </button>
                  <button
                    class="mini"
                    onclick={(e) => {
                      e.stopPropagation();
                      delFlag(f.id);
                    }}
                  >
                    删除
                  </button>
                </div>
              {/each}
            {/if}
          </div>
        {:else}
          <div class="page-head">
            <h1>人工精选</h1>
          </div>
          {#if cards.length > 0}
            <div class="hint" style="margin-bottom:12px">
              与快速模式共用源目录:{settings?.srcDir}——在下方点「精选」进入时间轴打点。
            </div>
            <div class="grid">
              {#each cards as m (m.path)}
                <div class="filmcard">
                  <div class="strip">
                    {#each m.thumbs as t (t)}
                      <img src={convertFileSrc(t)} loading="lazy" alt="" draggable="false" />
                    {/each}
                  </div>
                  <div class="meta">
                    <span class="fname" title={m.path}>{m.filename}</span>
                    {#if flagCounts[m.path]}
                      <span class="badge">⚑{flagCounts[m.path]}</span>
                    {/if}
                    <span class="badge">{m.duration.toFixed(1)}s</span>
                    <button class="mini" onclick={() => openPicker(m)}>精选</button>
                  </div>
                </div>
              {/each}
            </div>
          {:else}
            <div class="placeholder">
              <div class="ph-icon">🎯</div>
              <h2>先选源目录</h2>
              <p>与快速模式共用源目录:{settings?.srcDir || "(未选择)"}。去快速模式或设置里选择后,这里会出现素材卡片。</p>
            </div>
          {/if}
        {/if}
      {:else if view === "gallery"}
        <div class="page-head galleryhead">
          <h1>画廊 · {galleryLabel}</h1>
          <span class="count">{selectedCount}/{galleryItems.length} 已选</span>
          <span class="grow"></span>
          <button onclick={toggleGalleryAll}>全选/反选</button>
          <button onclick={removeGallerySelected} disabled={!selectedCount}>移除所选</button>
          <button onclick={() => (view = pickerOpen ? "picker" : "quick")}>返回</button>
        </div>
        {#if galleryItems.length === 0}
          <div class="placeholder">
            <div class="ph-icon">🖼</div>
            <h2>队列已清空</h2>
            <p>全部处理完毕——可返回继续打点,或去「导出记录」查看流水。</p>
          </div>
        {:else}
          <div class="ggrid">
            {#each galleryItems as g, i (i)}
              <div class="gcard" class:off={!g.selected}>
                <div class="gthumb">
                  {#if g.thumb}
                    <img src={convertFileSrc(g.thumb)} alt="" loading="lazy" />
                  {:else}
                    <div class="gph mono">{g.filename}</div>
                  {/if}
                  <label class="gsel">
                    <input type="checkbox" bind:checked={g.selected} />
                  </label>
                  <button
                    class="mini gdel"
                    onclick={() => (galleryItems = galleryItems.filter((_, j) => j !== i))}
                  >
                    划掉
                  </button>
                </div>
                <div class="meta">
                  <span class="fname" title={g.src}>{g.filename}</span>
                  <span class="badge mono">T{g.flag.center_t.toFixed(3)}</span>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {:else if view === "records"}
        <div class="page-head">
          <h1>导出记录</h1>
        </div>
        <section class="card">
          {#if exports.length === 0}
            <div class="hint">还没有导出记录——去快速模式跑一批。</div>
          {:else}
            <table>
              <thead>
                <tr>
                  <th>时间</th>
                  <th>源视频</th>
                  <th>中心</th>
                  <th>窗宽</th>
                </tr>
              </thead>
              <tbody>
                {#each exports as x (x.id)}
                  <tr>
                    <td class="mono">
                      {new Date(x.createdAt * 1000).toLocaleString("zh-CN", { hour12: false })}
                    </td>
                    <td class="mono" title={x.exportPath}>{x.mediaFilename}</td>
                    <td class="mono">T{x.centerT.toFixed(3)}</td>
                    <td class="mono">{x.windowW.toFixed(1)}s</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {/if}
        </section>
      {:else if view === "logs"}
        <div class="page-head loghead">
          <h1>日志</h1>
          <span class="count">{log.length} 条</span>
          <span class="grow"></span>
          <button class="mini" onclick={clearLog}>清空</button>
        </div>
        <div class="logpage" bind:this={logBody}>
          {#if log.length === 0}
            <div class="hint">暂无日志。扫描、导出与设置操作都会记录在这里。</div>
          {:else}
            {#each log as l (l.id)}
              <div class="logline {l.kind}">
                <span class="lt">{l.t}</span><span class="lm">{l.msg}</span>
              </div>
            {/each}
          {/if}
        </div>
      {:else}
        <div class="page-head">
          <h1>设置</h1>
        </div>
        {#if draft}
          <section class="card">
            <h2>目录</h2>
            <div class="row">
              <label>源目录</label>
              <input readonly value={draft.srcDir} placeholder="快速模式与人工精选共用" />
              <button onclick={() => pickDir("src")}>选择…</button>
            </div>
            <div class="row">
              <label>导出目录</label>
              <input readonly value={draft.exportDir} placeholder="动图将落在此目录" />
              <button onclick={() => pickDir("out")}>选择…</button>
            </div>
            <div class="hint">源目录跨模式共用:这里选一次,快速模式与人工精选同步生效。</div>
          </section>
          <section class="card">
            <h2>快速模式参数</h2>
            <div class="row">
              <label>窗宽 W</label>
              <select bind:value={draft.windowW}>
                {#each [2.0, 3.0, 4.0] as w (w)}
                  <option value={w}>{w.toFixed(1)}s</option>
                {/each}
              </select>
              <span class="hint">单个动图覆盖的时长</span>
            </div>
            <div class="row">
              <label>抖动 Δ</label>
              <select bind:value={draft.jitter}>
                {#each [0, 0.3, 0.6, 1.0, 1.5] as d (d)}
                  <option value={d}>{d.toFixed(1)}s</option>
                {/each}
              </select>
              <span class="hint">0 = 完全固定、可复现</span>
            </div>
            <div class="row">
              <label>张数策略</label>
              <label class="inline">
                <input type="checkbox" bind:checked={draft.byLength} /> 按长度递增
              </label>
              {#if draft.byLength}
                <span>封顶</span>
                <select bind:value={draft.maxN}>
                  {#each [3, 4, 5, 6, 7, 8, 9, 10, 11, 12] as n (n)}
                    <option value={n}>{n}</option>
                  {/each}
                </select>
              {:else}
                <span class="hint">固定 3 张:不随长度增长、不泛滥</span>
              {/if}
            </div>
          <div class="row">
            <label>像素探针</label>
            <label class="inline">
              <input type="checkbox" bind:checked={draft.skipBlack} /> 跳黑帧
            </label>
            <label class="inline">
              <input type="checkbox" bind:checked={draft.findSharpest} /> 寻最清晰帧
            </label>
          </div>
          <div class="hint">
            选段时自动避开开头黑帧、把窗中心挪到 ±0.5s 内最清晰的帧(PRD §6.4);精选模式 F 键用同一算法(±1.5s)。
          </div>
          <div class="row">
            <button class="primary" onclick={saveSettings}>保存</button>
            <button onclick={resetSettings}>恢复默认</button>
            {#if saved}<span class="hint">✓ 已保存,立即生效</span>{/if}
          </div>
          </section>
        {/if}
        <section class="card">
          <h2>导出格式</h2>
          <ul class="samples">
            <li>vivo:同名配对(D13)· JPEG + MP4 · H.264 Constrained Baseline · 双端实况凭据</li>
            <li>苹果实况(HEIC + MOV)与 GCamera 单文件(小米/三星)随后续里程碑接入</li>
          </ul>
        </section>
      {/if}
    </div>

      {#if view === "quick"}
        <div class="actionbar">
          <span class="status" class:mono={exporting}>{statusText}</span>
          <span class="grow"></span>
          <button
            class="primary exportbtn"
            onclick={doExport}
            disabled={scanning || exporting || !settings?.srcDir || !settings?.exportDir}
          >
            {exporting ? `导出中 ${pct}%` : "开始导出"}
          </button>
        </div>
      {:else if view === "gallery"}
        <div class="actionbar">
          <span class="status">
            {galleryBusy ? "导出中…" : `${selectedCount} 张待导出 · 关闭窗口 = 放弃所选`}
          </span>
          <span class="grow"></span>
          <button
            class="primary exportbtn"
            onclick={confirmGalleryExport}
            disabled={!selectedCount || galleryBusy}
          >
            {galleryBusy ? "导出中…" : `确认导出 ${selectedCount} 张`}
          </button>
        </div>
      {/if}
  </main>
</div>

<style>
  .shell {
    display: flex;
    height: 100vh;
    overflow: hidden;
  }

  aside {
    background: #0d0d10;
  }

  aside:first-child {
    width: 200px;
    flex: none;
    display: flex;
    flex-direction: column;
    border-right: 1px solid rgba(255, 255, 255, 0.07);
    padding: 16px 10px 12px;
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
  }

  .nav-item {
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
    padding: 10px 12px;
    border: none;
    border-radius: 8px;
    color: rgba(255, 255, 255, 0.62);
    font-size: 14px;
    background: transparent;
  }

  .nav-item:hover {
    background: rgba(255, 255, 255, 0.06);
    color: #fff;
  }

  .nav-item.active {
    background: rgba(255, 255, 255, 0.1);
    color: #fff;
    border: none;
    box-shadow: inset 2px 0 0 #f2f2f2;
  }

  .nav-item .ico {
    filter: grayscale(1);
    font-size: 15px;
  }

  .soon {
    margin-left: auto;
    font-size: 10px;
    color: rgba(255, 255, 255, 0.35);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 999px;
    padding: 1px 7px;
  }

  .foot {
    padding: 12px 8px 0;
    border-top: 1px solid rgba(255, 255, 255, 0.07);
  }

  .ver {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.5);
  }

  .foot .sub {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.28);
    margin-top: 2px;
  }

  main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: #0a0a0c;
  }

  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 22px 26px 30px;
  }

  .actionbar {
    border-top: 1px solid rgba(255, 255, 255, 0.08);
    background: #0d0d10;
    padding: 12px 26px;
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .actionbar .status {
    color: rgba(255, 255, 255, 0.55);
    font-size: 13px;
  }

  .exportbtn {
    padding: 10px 30px;
    font-size: 15px;
    border-radius: 8px;
  }

  .page-head {
    margin-bottom: 16px;
  }

  .page-head h1 {
    font-size: 20px;
    margin: 0;
    font-weight: 700;
    color: #fff;
  }

  .loghead {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .loghead .count {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.4);
  }

  .loghead .mini {
    padding: 2px 12px;
    font-size: 12px;
    border-radius: 6px;
  }

  .logpage {
    background: #0d0d10;
    border: 1px solid rgba(255, 255, 255, 0.07);
    border-radius: 12px;
    padding: 12px 16px;
    min-height: 60vh;
    max-height: calc(100vh - 190px);
    overflow-y: auto;
    font-family: Consolas, monospace;
    font-size: 12.5px;
    line-height: 1.9;
  }

  .logline {
    display: flex;
    gap: 12px;
    color: rgba(255, 255, 255, 0.6);
    word-break: break-all;
  }

  .logline .lt {
    flex: none;
    width: 76px;
    color: rgba(255, 255, 255, 0.3);
  }

  .logline.ok .lm {
    color: #fff;
  }

  .logline.warn .lm {
    color: rgba(255, 255, 255, 0.85);
  }

  .logline.err .lm {
    color: rgba(255, 255, 255, 0.95);
    font-weight: 600;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 8px 0;
    flex-wrap: wrap;
  }

  .row label {
    color: rgba(255, 255, 255, 0.45);
    min-width: 56px;
    font-size: 13px;
  }

  .row input {
    flex: 1;
    min-width: 240px;
  }

  .inline {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    color: rgba(255, 255, 255, 0.75);
  }

  .inline input[type="checkbox"] {
    width: auto;
    min-width: 0;
    flex: none;
  }

  select {
    width: 90px;
  }

  .card {
    background: #121317;
    border: 1px solid rgba(255, 255, 255, 0.07);
    border-radius: 12px;
    padding: 16px 18px;
    margin-bottom: 14px;
  }

  .card h2 {
    font-size: 14px;
    font-weight: 600;
    margin: 0 0 12px;
    color: rgba(255, 255, 255, 0.85);
  }

  .card > .row span {
    color: rgba(255, 255, 255, 0.45);
    font-size: 13px;
  }

  .grow {
    flex: 1;
  }

  .hint {
    color: rgba(255, 255, 255, 0.4);
    font-size: 12px;
    margin: 6px 0;
  }

  .mono {
    font-family: Consolas, monospace;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 12px;
  }

  .filmcard {
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 10px;
    overflow: hidden;
    transition: border-color 0.15s;
  }

  .filmcard:hover {
    border-color: rgba(255, 255, 255, 0.28);
  }

  .strip {
    display: flex;
    height: 64px;
  }

  .strip img {
    flex: 1;
    min-width: 0;
    object-fit: cover;
    display: block;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
  }

  .fname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: rgba(255, 255, 255, 0.8);
  }

  .badge {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.75);
    background: rgba(255, 255, 255, 0.08);
    border-radius: 999px;
    padding: 1px 8px;
    flex: none;
  }

  .badge.dim {
    color: rgba(255, 255, 255, 0.4);
  }

  .samples {
    list-style: none;
    margin: 0;
    padding: 0;
    color: rgba(255, 255, 255, 0.62);
    font-size: 13px;
    line-height: 2;
  }

  .bad {
    color: rgba(255, 255, 255, 0.5);
    word-break: break-all;
  }

  .strong {
    color: #fff;
  }

  .dim {
    color: rgba(255, 255, 255, 0.45);
  }

  .error {
    border-color: rgba(255, 255, 255, 0.25);
    background: rgba(255, 255, 255, 0.04);
    color: rgba(255, 255, 255, 0.8);
  }

  .placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    min-height: 46vh;
    color: rgba(255, 255, 255, 0.5);
    text-align: center;
  }

  .ph-icon {
    font-size: 40px;
    filter: grayscale(1);
    opacity: 0.7;
  }

  .placeholder h2 {
    color: rgba(255, 255, 255, 0.8);
    font-size: 16px;
    margin: 14px 0 6px;
  }

  .placeholder p {
    max-width: 460px;
    font-size: 13px;
    line-height: 1.8;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }

  th {
    text-align: left;
    color: rgba(255, 255, 255, 0.4);
    font-weight: 500;
    padding: 6px 10px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.1);
  }

  td {
    padding: 7px 10px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.05);
    color: rgba(255, 255, 255, 0.75);
  }

  td.mono {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 320px;
  }

  progress {
    width: 100%;
    height: 8px;
  }

  /* —— 人工精选(M3)—— */
  .pickhead {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .phtitle {
    font-size: 16px;
    max-width: 420px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .mini {
    padding: 2px 10px;
    font-size: 12px;
    border-radius: 6px;
    flex: none;
  }

  .libhead {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .videobox {
    position: relative;
    background: #000;
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 10px;
    overflow: hidden;
    margin-bottom: 10px;
  }

  .videobox video {
    display: block;
    width: 100%;
    max-height: 40vh;
    background: #000;
  }

  .vtime {
    position: absolute;
    right: 10px;
    bottom: 8px;
    background: rgba(0, 0, 0, 0.65);
    color: rgba(255, 255, 255, 0.85);
    border-radius: 6px;
    padding: 2px 8px;
    font-size: 12px;
    pointer-events: none;
  }

  .tlhint {
    margin-bottom: 8px;
  }

  .tl-wrap {
    overflow-x: auto;
    overflow-y: hidden;
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: 10px;
    background: #0d0d10;
    padding: 0;
    margin-bottom: 14px;
  }

  .track {
    position: relative;
    height: 88px;
    user-select: none;
    cursor: copy;
  }

  .track .strip {
    position: absolute;
    inset: 0;
    display: flex;
  }

  .track .strip img {
    height: 100%;
    object-fit: cover;
    display: block;
    pointer-events: none;
  }

  .twin {
    position: absolute;
    top: 0;
    bottom: 0;
    border: 1px solid rgba(255, 255, 255, 0.55);
    background: rgba(255, 255, 255, 0.08);
    pointer-events: none;
  }

  .twin.sel {
    border-color: #f2f2f2;
    background: rgba(255, 255, 255, 0.16);
  }

  .twin.junk {
    opacity: 0.35;
    border-style: dashed;
  }

  .flagmark {
    position: absolute;
    bottom: 0;
    transform: translateX(-50%);
    background: #0d0d10;
    border: 1px solid #f2f2f2;
    border-bottom: none;
    border-radius: 6px 6px 0 0;
    padding: 1px 5px 0;
    font-size: 12px;
    cursor: grab;
    line-height: 1.4;
  }

  .flagmark.sel {
    background: #f2f2f2;
  }

  .flagmark.junk {
    opacity: 0.4;
  }

  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: #f2f2f2;
    pointer-events: none;
  }

  .flist {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .frow {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 8px;
    cursor: pointer;
    font-size: 13px;
    color: rgba(255, 255, 255, 0.75);
  }

  .frow:hover {
    border-color: rgba(255, 255, 255, 0.3);
  }

  .frow.sel {
    border-color: rgba(255, 255, 255, 0.5);
    background: rgba(255, 255, 255, 0.05);
  }

  .frow.junk {
    opacity: 0.45;
  }

  .frow .fidx {
    color: rgba(255, 255, 255, 0.4);
    flex: none;
  }

  /* —— 画廊(Screen C,M4)—— */
  .galleryhead {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .galleryhead .count {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.4);
  }

  .ggrid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 12px;
  }

  .gcard {
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 10px;
    overflow: hidden;
  }

  .gcard.off {
    opacity: 0.35;
  }

  .gthumb {
    position: relative;
    height: 96px;
    background: #000;
  }

  .gthumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .gph {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    color: rgba(255, 255, 255, 0.35);
    font-size: 11px;
    padding: 0 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .gsel {
    position: absolute;
    left: 8px;
    top: 8px;
    background: rgba(0, 0, 0, 0.6);
    border-radius: 6px;
    padding: 2px 4px;
    display: flex;
  }

  .gsel input {
    width: auto;
    min-width: 0;
    flex: none;
  }

  .gdel {
    position: absolute;
    right: 8px;
    top: 8px;
  }
</style>
