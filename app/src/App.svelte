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
    tlThumbs?: string[];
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
  let scrollEl = $state<HTMLDivElement | null>(null);
  let rulerEl = $state<HTMLDivElement | null>(null);
  let undoStack: Flag[][] = [];
  let redoStack: Flag[][] = [];
  let saveTimer: ReturnType<typeof setTimeout> | null = null;
  const SPEEDS = [0.5, 1, 2];
  let speedIdx = $state(1);
  // 时间轴视口(Concat 式):刻度只渲染可视窗,滚动/缩放恒定少量 DOM
  let tlView = $state({ left: 0, w: 1200 });
  let hoverT = $state<number | null>(null);
  let scrubbing = $state(false);
  // 预览舞台(D24):默认 fit,手动缩放/平移后停住直到再 fit
  let stageEl = $state<HTMLDivElement | null>(null);
  let stageScale = $state(1);
  let stageX = $state(0);
  let stageY = $state(0);
  // 布局记忆(D24):旗标列表宽 / 时间轴高,localStorage 持久化
  let flistW = $state(280);
  let tlH = $state(180);
  const LS_LAYOUT = "tolive.picker.layout";

  function loadLayout() {
    try {
      const raw = localStorage.getItem(LS_LAYOUT);
      if (!raw) return;
      const l = JSON.parse(raw) as { flistW?: number; tlH?: number };
      if (typeof l.flistW === "number")
        flistW = Math.min(420, Math.max(220, l.flistW));
      if (typeof l.tlH === "number") tlH = Math.min(380, Math.max(150, l.tlH));
    } catch {}
  }
  loadLayout();

  function saveLayout() {
    try {
      localStorage.setItem(LS_LAYOUT, JSON.stringify({ flistW, tlH }));
    } catch {}
  }

  const stageFitted = $derived(stageScale === 1 && stageX === 0 && stageY === 0);
  // 轨道高度随时间轴高度伸缩(D24 A6):tbar 36 + 标尺 22 + 边框 2
  const trackH = $derived(Math.max(88, tlH - 60));

  $effect(() => {
    if (videoEl) videoEl.playbackRate = SPEEDS[speedIdx];
  });

  $effect(() => {
    const el = scrollEl;
    if (!el) return;
    const sync = () => {
      tlView = { left: el.scrollLeft, w: el.clientWidth };
    };
    sync();
    el.addEventListener("scroll", sync, { passive: true });
    window.addEventListener("resize", sync);
    return () => {
      el.removeEventListener("scroll", sync);
      window.removeEventListener("resize", sync);
    };
  });

  // —— 画廊(Screen C,M4)——
  let galleryItems = $state<GalleryItem[]>([]);
  let galleryLabel = $state("");
  let galleryBusy = $state(false);

  // —— 右键菜单(素材卡片)——
  let ctx = $state<{ x: number; y: number; media: MediaCard } | null>(null);

  function openCtx(e: MouseEvent, m: MediaCard) {
    e.preventDefault();
    ctx = {
      x: Math.min(e.clientX, window.innerWidth - 200),
      y: Math.min(e.clientY, window.innerHeight - 110),
      media: m,
    };
  }

  function closeCtx() {
    ctx = null;
  }

  async function ctxOpenFolder() {
    const p = ctx?.media.path;
    if (!p) return;
    const i = Math.max(p.lastIndexOf("\\"), p.lastIndexOf("/"));
    try {
      await invoke("open_dir", { dir: i > 0 ? p.slice(0, i) : p });
    } catch (e) {
      appendLog(String(e), "err");
    }
    closeCtx();
  }

  const NAVS: { view: View; label: string; icon: string }[] = [
    { view: "quick", label: "快速模式", icon: "zap" },
    { view: "picker", label: "人工精选", icon: "crosshair" },
    { view: "records", label: "导出记录", icon: "history" },
    { view: "logs", label: "日志", icon: "terminal" },
    { view: "settings", label: "设置", icon: "sliders" },
  ];

  // 线性描边图标(lucide 轮廓)
  const ICONS: Record<string, string> = {
    zap: '<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>',
    crosshair:
      '<circle cx="12" cy="12" r="10"/><line x1="22" x2="18" y1="12" y2="12"/><line x1="6" x2="2" y1="12" y2="12"/><line x1="12" x2="12" y1="6" y2="2"/><line x1="12" x2="12" y1="22" y2="18"/>',
    history:
      '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/>',
    terminal:
      '<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>',
    sliders:
      '<line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/>',
    flag: '<path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"/><line x1="4" x2="4" y1="22" y2="15"/>',
    "chevron-left": '<path d="m15 18-6-6 6-6"/>',
    "chevron-right": '<path d="m9 18 6-6-6-6"/>',
    "skip-back":
      '<polygon points="19 20 9 12 19 4 19 20"/><line x1="5" x2="5" y1="19" y2="5"/>',
    "skip-fwd":
      '<polygon points="5 4 15 12 5 20 5 4"/><line x1="19" x2="19" y1="5" y2="19"/>',
    plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',
    minus: '<path d="M5 12h14"/>',
    "maximize-2":
      '<polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" x2="14" y1="3" y2="10"/><line x1="3" x2="10" y1="21" y2="14"/>',
    "undo-2":
      '<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5v0a5.5 5.5 0 0 1-5.5 5.5H11"/>',
    "redo-2":
      '<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5v0A5.5 5.5 0 0 0 9.5 20H13"/>',
    x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
    "trash-2":
      '<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>',
    play: '<polygon points="6 3 20 12 6 21 6 3"/>',
    pause: '<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>',
    check: '<path d="M20 6 9 17l-5-5"/>',
    "folder-open":
      '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>',
    image:
      '<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>',
    "triangle-alert":
      '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
  };

  function iconSvg(name: string): string {
    return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name] ?? ""}</svg>`;
  }

  let log = $state<LogLine[]>([]);
  let logSeq = 0;
  let logBody = $state<HTMLDivElement | null>(null);

  function appendLog(msg: string, kind: LogLine["kind"] = "info") {
    const t = new Date().toLocaleTimeString("zh-CN", { hour12: false });
    log = [...log.slice(-999), { id: ++logSeq, t, msg, kind }];
  }

  // —— Toast(D23,Concat 模式):瞬时反馈浮出,错误停留更久;重要事件仍同步进日志 ——
  let toasts = $state<{ id: number; msg: string; kind: "ok" | "warn" | "err" }[]>([]);
  let toastSeq = 0;

  function notify(msg: string, kind: "ok" | "warn" | "err" = "ok") {
    const id = ++toastSeq;
    toasts = [...toasts.slice(-3), { id, msg, kind }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, kind === "ok" ? 3200 : 5200);
  }

  function dismissToast(id: number) {
    toasts = toasts.filter((t) => t.id !== id);
  }

  function clearLog() {
    log = [];
  }

  // 右键菜单:点任意处关闭;Esc 在捕获阶段拦下,避免同时退出精选
  $effect(() => {
    if (!ctx) return;
    const close = () => (ctx = null);
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        ctx = null;
      }
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", key, true);
    };
  });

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
      notify(`素材库就绪 ${cards.length} 个视频`);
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
      notify(
        `导出完成:成功 ${report.ok} · 失败 ${report.failed.length}`,
        kind === "ok" ? "ok" : "warn",
      );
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
      notify("设置已保存,立即生效");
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
      notify("已恢复出厂默认", "warn");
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
      pxPerSec = Math.max(0.25, Math.min(600, 900 / Math.max(pm.duration, 0.1)));
      stageFit();
      pickerOpen = true;
      view = "picker";
      appendLog(`进入精选:${m.filename}(已有旗标 ${flags.length})`);
      // 高密度时间轴条(D21):后台抽取,好了就地替换;失败不提示性打断
      invoke<string[]>("gen_tl_strip", { src: m.path, duration: probe.duration })
        .then((paths) => {
          if (pm && pm.path === m.path) pm = { ...pm, tlThumbs: paths };
        })
        .catch((e) => appendLog(`时间轴条:${e}`, "warn"));
    } catch (e) {
      errMsg = String(e);
      appendLog(String(e), "err");
    }
  }

  const mediaIdx = $derived(
    pm ? cards.findIndex((c) => c.path === pm!.path) : -1,
  );

  // 上/下一条(D21):先落盘当前旗标,再无缝换片
  async function goMedia(delta: number) {
    if (!pm || cards.length < 2) return;
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    invoke("save_flags", { src: pm.path, flags }).catch(() => {});
    const i = cards.findIndex((c) => c.path === pm!.path);
    const next = cards[(i + delta + cards.length) % cards.length];
    if (next) await openPicker(next);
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
    followPlayhead();
  }

  // 播放头越出视口时,让时间轴跟随滚动(D21)
  function followPlayhead() {
    const el = scrollEl;
    if (!el || !pm) return;
    const x = curTime * pxPerSec;
    if (x < el.scrollLeft + 60 || x > el.scrollLeft + el.clientWidth - 60) {
      el.scrollLeft = Math.max(0, x - el.clientWidth / 2);
    }
  }

  function togglePlay() {
    if (!videoEl) return;
    if (videoEl.paused) videoEl.play().catch(() => {});
    else videoEl.pause();
  }

  function onRulerClick(e: MouseEvent) {
    if (!rulerEl || !pm) return;
    const rect = rulerEl.getBoundingClientRect();
    seekTo((e.clientX - rect.left) / pxPerSec);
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

  const ZOOM_MIN = 0.25;
  const ZOOM_MAX = 1200;

  // 缩放一个因数,锚点时刻保持在原屏幕位置;无锚点时用 Concat 的默认:
  // 播放头在视口内则锚播放头,否则锚视口中心。
  function zoomSteps(factor: number, anchorT?: number) {
    const el = scrollEl;
    if (!el || !pm) return;
    const before = pxPerSec;
    const after = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, before * factor));
    if (after === before) return;
    let at: number;
    let mx: number;
    if (anchorT != null) {
      at = anchorT;
      mx = at * before - el.scrollLeft;
    } else {
      const phx = curTime * before;
      if (phx >= el.scrollLeft && phx <= el.scrollLeft + el.clientWidth) {
        at = curTime;
        mx = phx - el.scrollLeft;
      } else {
        at = (el.scrollLeft + el.clientWidth / 2) / before;
        mx = el.clientWidth / 2;
      }
    }
    pxPerSec = after;
    requestAnimationFrame(() => {
      if (scrollEl) scrollEl.scrollLeft = Math.max(0, at * after - mx);
    });
  }

  // 适配全片(Concat ZoomToFit):时长 ×1.05 摊到视口宽
  function zoomFit() {
    if (!scrollEl || !pm) return;
    pxPerSec = Math.min(
      ZOOM_MAX,
      Math.max(ZOOM_MIN, scrollEl.clientWidth / (pm.duration * 1.05)),
    );
    requestAnimationFrame(() => {
      if (scrollEl) scrollEl.scrollLeft = 0;
    });
  }

  // 滚轮 = 平移;Ctrl/⌘+滚轮 = 以光标为锚缩放(D22:与手势成正比,触控板不跳档)
  function onWheel(e: WheelEvent) {
    if (!pm || !scrollEl) return;
    e.preventDefault();
    if (e.ctrlKey || e.metaKey) {
      const factor = Math.min(2, Math.max(0.5, Math.pow(1.0025, -e.deltaY)));
      const rect = scrollEl.getBoundingClientRect();
      const t = (scrollEl.scrollLeft + e.clientX - rect.left) / pxPerSec;
      zoomSteps(factor, t);
    } else {
      scrollEl.scrollLeft += e.deltaY + e.deltaX;
    }
  }

  // 悬停预览线:时刻跟随指针(Concat 的 hover 轴)
  function tlMove(e: MouseEvent) {
    if (!scrollEl || !pm) return;
    const rect = scrollEl.getBoundingClientRect();
    const t = (e.clientX - rect.left + scrollEl.scrollLeft) / pxPerSec;
    hoverT = Math.min(Math.max(t, 0), pm.duration);
  }

  function tlLeave() {
    hoverT = null;
  }

  // —— 预览舞台(D24,Concat monitor 模式):fit 默认;Ctrl+滚轮锚点缩放;拖拽平移;双击回 fit ——
  function stageFit() {
    stageScale = 1;
    stageX = 0;
    stageY = 0;
  }

  function onStageWheel(e: WheelEvent) {
    if (!stageEl) return;
    e.preventDefault();
    if (e.ctrlKey || e.metaKey) {
      const rect = stageEl.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      const before = stageScale;
      const after = Math.min(
        4,
        Math.max(0.25, before * Math.pow(1.0025, -e.deltaY)),
      );
      if (after === before) return;
      stageX = mx - ((mx - stageX) * after) / before;
      stageY = my - ((my - stageY) * after) / before;
      stageScale = after;
    } else {
      stageX += e.deltaX;
      stageY += e.deltaY;
    }
  }

  function onStageDown(e: MouseEvent) {
    if (e.button !== 0) return;
    const sx = e.clientX;
    const sy = e.clientY;
    const ox = stageX;
    const oy = stageY;
    let moved = false;
    const move = (ev: MouseEvent) => {
      const dx = ev.clientX - sx;
      const dy = ev.clientY - sy;
      if (Math.abs(dx) + Math.abs(dy) > 2) moved = true;
      if (moved) {
        stageX = ox + dx;
        stageY = oy + dy;
      }
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  // —— 分隔条(D24,Concat splitter):悬停显线、全长度、拖拽记忆 ——
  function startVSplit(e: MouseEvent) {
    e.preventDefault();
    const startX = e.clientX;
    const startW = flistW;
    const move = (ev: MouseEvent) => {
      flistW = Math.min(420, Math.max(220, startW - (ev.clientX - startX)));
    };
    const up = () => {
      saveLayout();
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  function startHSplit(e: MouseEvent) {
    e.preventDefault();
    const startY = e.clientY;
    const startH = tlH;
    const move = (ev: MouseEvent) => {
      tlH = Math.min(380, Math.max(150, startH - (ev.clientY - startY)));
    };
    const up = () => {
      saveLayout();
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  // 播放头倒三角可拖(Concat):按住横向拖 = seek
  function onPlayheadDown(e: MouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    const move = (ev: MouseEvent) => {
      if (!scrollEl || !pm) return;
      const rect = scrollEl.getBoundingClientRect();
      seekTo((ev.clientX - rect.left + scrollEl.scrollLeft) / pxPerSec);
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  function stepFrame(d: number) {
    videoEl?.pause();
    seekTo(curTime + d / (pm?.fps || 24));
  }

  // 刻度尺 = 擦洗条(Concat):按下即 seek,拖动跟随
  function onRulerDown(e: MouseEvent) {
    if (!pm) return;
    scrubbing = true;
    onRulerClick(e);
    const move = (ev: MouseEvent) => onRulerClick(ev);
    const up = () => {
      scrubbing = false;
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  // 刻度步长梯(Concat format.rs 梯子 + 90px 最小间距),只渲染可视窗
  const rulerTicks = $derived.by(() => {
    if (!pm) return [];
    const steps = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800];
    const step = steps.find((s) => s * pxPerSec >= 90) ?? 3600;
    const first =
      Math.max(0, Math.floor(tlView.left / pxPerSec / step) * step);
    const last = Math.min(
      pm.duration,
      (tlView.left + tlView.w) / pxPerSec + step,
    );
    const ticks: { x: number; label: string }[] = [];
    for (let t = first; t <= last + 1e-6; t += step) {
      ticks.push({ x: t * pxPerSec, label: fmtTick(t, step) });
    }
    return ticks;
  });

  function fmtTick(t: number, step: number): string {
    if (step < 1) return `${t.toFixed(2)}s`;
    if (t < 60) return `${Math.round(t)}s`;
    const m = Math.floor(t / 60);
    const s = Math.round(t) % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  // 时间轴帧序列:高密度条优先(未就绪先用库 16 张),缩小时按密度抽稀渲染
  const tlFrames = $derived.by(() => {
    const list = pm?.tlThumbs?.length ? pm.tlThumbs : (pm?.thumbs ?? []);
    if (!pm || !list.length) return [] as { src: string; w: number }[];
    const span = pm.duration / list.length;
    const k = Math.max(1, Math.round((span * pxPerSec) / 140));
    const frames: { src: string; w: number }[] = [];
    for (let i = 0; i < list.length; i += k) {
      frames.push({ src: convertFileSrc(list[i]), w: span * pxPerSec * k });
    }
    return frames;
  });

  // 快捷键单表(D23,Concat keymap 模式):分发、按钮 title、提示条同源
  interface ScEntry {
    id: string;
    label: string;
    keys: string[];
    test: (e: KeyboardEvent) => boolean;
    run: (e: KeyboardEvent) => void;
    prevent?: boolean;
    hint?: boolean;
  }

  const plain = (e: KeyboardEvent) => !e.ctrlKey && !e.metaKey && !e.altKey;

  const SC: ScEntry[] = [
    {
      id: "play", label: "播放/暂停", keys: ["Space"], prevent: true, hint: true,
      test: (e) => e.key === " " && plain(e), run: () => togglePlay(),
    },
    {
      id: "frame-prev", label: "上一帧", keys: ["J"],
      test: (e) => (e.key === "j" || e.key === "J") && plain(e),
      run: () => stepFrame(-1),
    },
    {
      id: "pause", label: "暂停", keys: ["K"],
      test: (e) => (e.key === "k" || e.key === "K") && plain(e),
      run: () => videoEl?.pause(),
    },
    {
      id: "frame-next", label: "下一帧", keys: ["L"],
      test: (e) => (e.key === "l" || e.key === "L") && plain(e),
      run: () => stepFrame(1),
    },
    {
      id: "flag", label: "落旗", keys: ["M"], hint: true,
      test: (e) => e.key === "m" && !e.shiftKey && plain(e),
      run: () => addFlagAt(curTime),
    },
    {
      id: "junk", label: "标废/取消", keys: ["Shift", "M"],
      test: (e) => e.key === "M" && plain(e),
      run: () => selId && toggleJunk(selId),
    },
    {
      id: "sharpest", label: "寻清晰帧", keys: ["F"], prevent: true,
      test: (e) => (e.key === "f" || e.key === "F") && plain(e),
      run: () => selId && doSharpest(selId),
    },
    {
      id: "delete", label: "删除旗标", keys: ["Del"],
      test: (e) => e.key === "Delete" || e.key === "Backspace",
      run: () => selId && delFlag(selId),
    },
    {
      id: "nudge", label: "微调旗标", keys: ["←", "→"], prevent: true,
      test: (e) => (e.key === "ArrowLeft" || e.key === "ArrowRight") && !!selId,
      run: (e) => nudgeSel((e.key === "ArrowRight" ? 1 : -1) * (e.altKey ? 0.5 : 0.1)),
    },
    {
      id: "step", label: "逐帧走", keys: ["←", "→"], prevent: true,
      test: (e) => (e.key === "ArrowLeft" || e.key === "ArrowRight") && !selId,
      run: (e) => seekTo(curTime + (e.key === "ArrowRight" ? 1 : -1) / (pm?.fps || 24)),
    },
    {
      id: "prev-media", label: "上一条", keys: ["PageUp"], prevent: true, hint: true,
      test: (e) => e.key === "PageUp", run: () => goMedia(-1),
    },
    {
      id: "next-media", label: "下一条", keys: ["PageDown"], prevent: true, hint: true,
      test: (e) => e.key === "PageDown", run: () => goMedia(1),
    },
    {
      id: "undo", label: "撤销", keys: ["Ctrl", "Z"], prevent: true,
      test: (e) => e.key === "z" && (e.ctrlKey || e.metaKey), run: () => undoPicker(),
    },
    {
      id: "redo", label: "重做", keys: ["Ctrl", "Y"], prevent: true,
      test: (e) => e.key === "y" && (e.ctrlKey || e.metaKey), run: () => redoPicker(),
    },
    {
      id: "export", label: "导出本片旗标", keys: ["E"], hint: true,
      test: (e) => (e.key === "e" || e.key === "E") && plain(e),
      run: () => openCurrentGallery(),
    },
    {
      id: "back", label: "返回", keys: ["Esc"], hint: true,
      test: (e) => e.key === "Escape", run: () => closePicker(),
    },
  ];

  function scTitle(id: string): string {
    const s = SC.find((x) => x.id === id);
    return s ? `${s.label}(${s.keys.join("+")})` : "";
  }

  function handleKey(e: KeyboardEvent) {
    if (view !== "picker" || !pm) return;
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA") return;
    for (const s of SC) {
      if (s.test(e)) {
        if (s.prevent) e.preventDefault();
        s.run(e);
        return;
      }
    }
  }

  // 拖时间码擦洗(Concat 监视器的 NumberField 手势):横向拖动 = 走带
  function startTimeDrag(e: MouseEvent) {
    if (!pm) return;
    const startX = e.clientX;
    const startT = curTime;
    const move = (ev: MouseEvent) => {
      seekTo(startT + (ev.clientX - startX) / 240);
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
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
      followPlayhead();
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
    notify(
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

  // 素材库文件名过滤(D23)
  let libQ = $state("");
  const shownCards = $derived.by(() => {
    const q = libQ.trim().toLowerCase();
    if (!q) return cards;
    return cards.filter((m) => m.filename.toLowerCase().includes(q));
  });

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
  {#snippet mediaCard(m: MediaCard)}
    <div
      class="filmcard"
      role="button"
      tabindex="0"
      onclick={() => openPicker(m)}
      onkeydown={(e) => e.key === "Enter" && openPicker(m)}
      oncontextmenu={(e) => openCtx(e, m)}
    >
      <div class="strip">
        {#each m.thumbs as t (t)}
          <img src={convertFileSrc(t)} loading="lazy" alt="" draggable="false" />
        {/each}
      </div>
      <div class="meta">
        <span class="fname" title={m.path}>{m.filename}</span>
        {#if flagCounts[m.path]}<span class="badge flag">⚑{flagCounts[m.path]}</span>{/if}
        <span class="badge">{m.duration.toFixed(1)}s</span>
        {#if m.lrf}<span class="badge dim">LRF</span>{/if}
      </div>
    </div>
  {/snippet}

  <aside>
    <nav>
      {#each NAVS as n (n.view)}
        <button
          class="nav-item"
          class:active={view === n.view}
          onclick={() => (view = n.view)}
        >
          <span class="ico">{@html iconSvg(n.icon)}</span>{n.label}
        </button>
      {/each}
    </nav>
    <div class="foot">
      <div class="ver">v0.1.0</div>
      <div class="sub">vivo 同名配对 · D13</div>
    </div>
  </aside>

  <main>
    {#if view === "quick"}
      <div class="page">
        <header class="bar">
          <h1>快速模式</h1>
          <span class="grow"></span>
          {#if flaggedSum > 0}
            <button class="btn ghost" onclick={exportAllFlags}>
              <span class="bi">{@html iconSvg("flag")}</span>批量导出旗标 · {flaggedSum}
            </button>
          {/if}
        </header>
        <div class="page-body">
          <div class="dirrow">
            <span class="dirlab">源目录</span>
            <input
              readonly
              placeholder="选择含 DJI 视频的文件夹"
              value={settings?.srcDir ?? ""}
            />
            <button class="btn outline" onclick={() => pickDir("src")}>选择…</button>
          </div>
          {#if scanning}
            <div class="scanrow">
              <progress max={scanProgress.total || 1} value={scanProgress.done}></progress>
              <span class="mono scann">{scanProgress.filename}</span>
            </div>
          {/if}
          {#if settings && settings.srcDir && !settings.exportDir}
            <div class="notice">
              <span class="bi">{@html iconSvg("triangle-alert")}</span>尚未设置导出目录——在「设置」中选择一次即可
            </div>
          {/if}
          {#if cards.length > 0}
            <div class="secthead">
              <span class="sectt">素材库</span>
              <span class="badge">{libQ ? `${shownCards.length}/${cards.length}` : cards.length}</span>
              <span class="grow"></span>
              {#if flaggedSum > 0}
                <span class="hint">⚑ {flaggedSum} 个旗标 · 跨 {flaggedMediaCount} 个视频</span>
              {/if}
              <input class="search" placeholder="搜索文件名…" bind:value={libQ} />
            </div>
            {#if shownCards.length > 0}
              <div class="grid">
                {#each shownCards as m (m.path)}{@render mediaCard(m)}{/each}
              </div>
            {:else}
              <div class="hint" style="margin:10px 2px">没有匹配「{libQ}」的文件。</div>
            {/if}
          {:else if !scanning && settings?.srcDir}
            <div class="placeholder">
              <span class="ph-ico">{@html iconSvg("folder-open")}</span>
              <h2>素材库为空</h2>
              <p>目录里没有发现 DJI 视频——确认路径与文件后重新选择。</p>
            </div>
          {:else if !settings?.srcDir}
            <div class="placeholder">
              <span class="ph-ico">{@html iconSvg("folder-open")}</span>
              <h2>先选择源目录</h2>
              <p>指向 DJI 素材所在文件夹(如 D:\DCIM\DJI_001),选好自动整理素材库。</p>
              <button class="btn outline" onclick={() => pickDir("src")}>选择源目录</button>
            </div>
          {/if}
          {#if errMsg}
            <div class="notice">
              <span class="bi">{@html iconSvg("triangle-alert")}</span>{errMsg}
            </div>
          {/if}
          {#if report}
            <section class="panel">
              <header class="panel-head">
                {#if report.failed.length === 0}
                  导出完成 · {report.ok} 张
                {:else}
                  导出完成 · {report.ok} 张成功 · {report.failed.length} 张失败
                {/if}
              </header>
              <div class="panel-body">
                {#if report.failed.length > 0}
                  <ul class="samples">
                    {#each report.failed as f (f)}
                      <li>{f}</li>
                    {/each}
                  </ul>
                {/if}
                <div class="row">
                  <button class="btn outline" onclick={openOutput}>
                    <span class="bi">{@html iconSvg("folder-open")}</span>打开导出目录
                  </button>
                </div>
              </div>
            </section>
          {/if}
        </div>
        <footer class="actionbar">
          <span class="status">{statusText}</span>
          <span class="grow"></span>
          <button
            class="btn primary lg"
            onclick={doExport}
            disabled={scanning || exporting || !settings?.srcDir || !settings?.exportDir}
          >
            {exporting ? `导出中 ${pct}%` : "开始导出"}
          </button>
        </footer>
      </div>
    {:else if view === "picker"}
      {#if pickerOpen && pm}
        <div class="picker">
          <header class="bar">
            <button class="btn ghost icon" onclick={closePicker} title={scTitle("back")}>
              <span class="bi">{@html iconSvg("chevron-left")}</span>
            </button>
            <button
              class="btn ghost icon"
              onclick={() => goMedia(-1)}
              disabled={cards.length < 2}
              title={scTitle("prev-media")}
            >
              <span class="bi">{@html iconSvg("skip-back")}</span>
            </button>
            <button
              class="btn ghost icon"
              onclick={() => goMedia(1)}
              disabled={cards.length < 2}
              title={scTitle("next-media")}
            >
              <span class="bi">{@html iconSvg("skip-fwd")}</span>
            </button>
            <span class="badge mono" title="素材位置">{mediaIdx + 1} / {cards.length}</span>
            <h1 class="phtitle">{pm.filename}</h1>
            <span class="badge">{pm.duration.toFixed(1)}s</span>
            <span class="badge dim mono">{pm.fps.toFixed(2)}fps</span>
            {#if pm.lrfPath}<span class="badge dim">LRF 预览</span>{/if}
            <span class="grow"></span>
            <button
              class="btn ghost icon"
              onclick={undoPicker}
              disabled={!undoStack.length}
              title={scTitle("undo")}
            >
              <span class="bi">{@html iconSvg("undo-2")}</span>
            </button>
            <button
              class="btn ghost icon"
              onclick={redoPicker}
              disabled={!redoStack.length}
              title={scTitle("redo")}
            >
              <span class="bi">{@html iconSvg("redo-2")}</span>
            </button>
            <button
              class="btn outline"
              onclick={() => selId && doSharpest(selId)}
              disabled={!selId}
              title={scTitle("sharpest")}
            >
              <span class="bi">{@html iconSvg("zap")}</span>寻清晰帧
            </button>
            <button
              class="btn primary"
              onclick={openCurrentGallery}
              title={scTitle("export")}
            >
              导出本片旗标({flags.filter((f) => !f.marked_junk).length})
            </button>
          </header>
          <div class="pmain">
            <div class="vstack">
              <div
                class="videobox"
                bind:this={stageEl}
                onwheel={onStageWheel}
                onmousedown={onStageDown}
                ondblclick={stageFit}
              >
                <div
                  class="stage-inner"
                  style={`transform:translate(${stageX}px,${stageY}px) scale(${stageScale})`}
                >
                  <video
                    bind:this={videoEl}
                    src={convertFileSrc(pm.lrfPath ?? pm.path)}
                    onplay={() => (playing = true)}
                    onpause={() => (playing = false)}
                  ></video>
                </div>
                {#if !stageFitted}
                  <button
                    class="btn ghost sm stage-fit"
                    onmousedown={(e) => e.stopPropagation()}
                    onclick={stageFit}
                  >
                    Fit
                  </button>
                {/if}
              </div>
              <div class="transport">
                <span
                  class="ttime mono"
                  onmousedown={startTimeDrag}
                  title="拖动擦洗时间"
                >
                  {curTime.toFixed(3)} / {pm.duration.toFixed(3)}s
                </span>
                <span class="grow"></span>
                <button
                  class="btn ghost icon-sm"
                  onclick={() => stepFrame(-1)}
                  title={scTitle("frame-prev")}
                >
                  <span class="bi">{@html iconSvg("chevron-left")}</span>
                </button>
                <button
                  class="btn ghost icon-sm"
                  onclick={togglePlay}
                  title={scTitle("play")}
                >
                  <span class="bi">
                    {@html iconSvg(playing ? "pause" : "play")}
                  </span>
                </button>
                <button
                  class="btn ghost icon-sm"
                  onclick={() => stepFrame(1)}
                  title={scTitle("frame-next")}
                >
                  <span class="bi">{@html iconSvg("chevron-right")}</span>
                </button>
                <span class="grow"></span>
                <div class="seg seg-sm" role="group" aria-label="播放速度">
                  {#each SPEEDS as s, i (s)}
                    <button
                      class="seg-item"
                      class:on={speedIdx === i}
                      onclick={() => (speedIdx = i)}
                    >
                      {s}×
                    </button>
                  {/each}
                </div>
              </div>
            </div>
            <div class="vsplit" onmousedown={startVSplit}></div>
            <aside class="flist" style={`width:${flistW}px`}>
              <div class="flist-head">旗标 · {flags.length}</div>
              <div class="flist-scroll">
                {#if flags.length === 0}
                  <div class="fempty">点击时间轴或按 M 在当前时刻落旗;导出时标废自动跳过。</div>
                {:else}
                  {#each flags as f, i (f.id)}
                    <div
                      class="frow"
                      class:sel={selId === f.id}
                      class:junk={f.marked_junk}
                      onclick={() => {
                        selId = f.id;
                        seekTo(f.center_t);
                      }}
                    >
                      <span class="fidx">#{i + 1}</span>
                      <span class="ftime mono">
                        T{f.center_t.toFixed(3)}<em>{f.start_t.toFixed(2)}–{f.end_t.toFixed(2)}s</em>
                      </span>
                      <span class="fbtns">
                        <button
                          class="btn sm ghost icon-sm"
                          title="寻清晰帧(F)"
                          onclick={(e) => {
                            e.stopPropagation();
                            doSharpest(f.id);
                          }}
                        >
                          <span class="bi">{@html iconSvg("zap")}</span>
                        </button>
                        <button
                          class="btn sm ghost"
                          onclick={(e) => {
                            e.stopPropagation();
                            toggleJunk(f.id);
                          }}
                        >
                          {f.marked_junk ? "取消标废" : "标废"}
                        </button>
                        <button
                          class="btn sm ghost icon-sm"
                          title="删除(Delete)"
                          onclick={(e) => {
                            e.stopPropagation();
                            delFlag(f.id);
                          }}
                        >
                          <span class="bi">{@html iconSvg("trash-2")}</span>
                        </button>
                      </span>
                    </div>
                  {/each}
                {/if}
              </div>
            </aside>
          </div>
          <div class="hsplit" onmousedown={startHSplit}></div>
          <div class="tlzone" style={`height:${tlH}px`}>
            <div class="tbar">
              <span class="hints">
                {#each SC.filter((s) => s.hint) as s (s.id)}
                  <span class="hint-item">
                    {#each s.keys as k (k)}<span class="kbd">{k}</span>{/each}{s.label}
                  </span>
                {/each}
              </span>
              <span class="grow"></span>
              <button class="btn ghost icon-sm" onclick={zoomFit} title="适配全片">
                <span class="bi">{@html iconSvg("maximize-2")}</span>
              </button>
              <button class="btn ghost icon-sm" onclick={() => zoomSteps(1 / 1.4)} title="缩小">
                <span class="bi">{@html iconSvg("minus")}</span>
              </button>
              <button class="btn ghost icon-sm" onclick={() => zoomSteps(1.4)} title="放大">
                <span class="bi">{@html iconSvg("plus")}</span>
              </button>
              <span class="badge dim mono"
                >缩放 {pxPerSec < 10 ? pxPerSec.toFixed(1) : Math.round(pxPerSec)}px/s</span
              >
            </div>
            <div class="tl-wrap" bind:this={scrollEl} onwheel={onWheel}>
              <div class="tl-inner" style={`width:${pm.duration * pxPerSec}px`} onmousemove={tlMove} onmouseleave={tlLeave}>
                <div class="ruler" bind:this={rulerEl} onmousedown={onRulerDown}>
                  {#each rulerTicks as tk (tk.x)}
                    <div class="tick" style={`left:${tk.x}px`}>{tk.label}</div>
                  {/each}
                </div>
                <div
                  class="track"
                  bind:this={trackEl}
                  style={`width:${pm.duration * pxPerSec}px;height:${trackH}px`}
                  onclick={onTrackClick}
                >
                  <div class="strip">
                    {#each tlFrames as f, i (i)}
                      <img src={f.src} style={`width:${f.w}px`} alt="" draggable="false" />
                    {/each}
                  </div>
                  {#each flags as f (f.id)}
                    <div
                      class="twin"
                      class:sel={selId === f.id}
                      class:junk={f.marked_junk}
                      style={`left:${f.start_t * pxPerSec}px;width:${Math.max((f.end_t - f.start_t) * pxPerSec, 2)}px`}
                    ></div>
                  {/each}
                  {#each flags as f (f.id)}
                    <div
                      class="flagmark"
                      class:sel={selId === f.id}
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
                      <span class="bi">{@html iconSvg("flag")}</span>
                    </div>
                  {/each}
                </div>
                <div
                  class="playhead"
                  style={`left:${curTime * pxPerSec}px`}
                  onmousedown={onPlayheadDown}
                >
                  <div class="ph-cap"></div>
                </div>
                {#if hoverT != null && !scrubbing}
                  <div class="hovline" style={`left:${hoverT * pxPerSec}px`}>
                    <span class="hovchip mono">{hoverT.toFixed(3)}</span>
                  </div>
                {/if}
              </div>
            </div>
          </div>
        </div>
      {:else}
        <div class="page">
          <header class="bar"><h1>人工精选</h1></header>
          <div class="page-body">
            {#if cards.length > 0}
              <div class="libbar">
                <span class="hint" style="margin:0">
                  与快速模式共用源目录:{settings?.srcDir}——点卡片进入时间轴打点。
                </span>
                <span class="grow"></span>
                <input class="search" placeholder="搜索文件名…" bind:value={libQ} />
              </div>
              {#if shownCards.length > 0}
                <div class="grid">
                  {#each shownCards as m (m.path)}{@render mediaCard(m)}{/each}
                </div>
              {:else}
                <div class="hint" style="margin:10px 2px">没有匹配「{libQ}」的文件。</div>
              {/if}
            {:else}
              <div class="placeholder">
                <span class="ph-ico">{@html iconSvg("crosshair")}</span>
                <h2>先选源目录</h2>
                <p>与快速模式共用源目录:{settings?.srcDir || "(未选择)"}。选好后这里会出现素材卡片。</p>
                <button class="btn outline" onclick={() => pickDir("src")}>选择源目录</button>
              </div>
            {/if}
          </div>
        </div>
      {/if}
    {:else if view === "gallery"}
      <div class="page">
        <header class="bar">
          <button
            class="btn ghost icon"
            onclick={() => (view = pickerOpen ? "picker" : "quick")}
            title="返回"
          >
            <span class="bi">{@html iconSvg("chevron-left")}</span>
          </button>
          <h1>画廊 · {galleryLabel}</h1>
          <span class="badge">{selectedCount}/{galleryItems.length} 已选</span>
          <span class="grow"></span>
          <button class="btn ghost" onclick={toggleGalleryAll}>全选/反选</button>
          <button class="btn ghost" onclick={removeGallerySelected} disabled={!selectedCount}>
            移除所选
          </button>
        </header>
        <div class="page-body">
          {#if galleryItems.length === 0}
            <div class="placeholder">
              <span class="ph-ico">{@html iconSvg("image")}</span>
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
                      class="btn sm ghost icon-sm gdel"
                      title="移除"
                      onclick={() =>
                        (galleryItems = galleryItems.filter((_, j) => j !== i))}
                    >
                      <span class="bi">{@html iconSvg("x")}</span>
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
        </div>
        <footer class="actionbar">
          <span class="status">
            {galleryBusy ? "导出中…" : `${selectedCount} 张待导出 · 返回即放弃未导出项`}
          </span>
          <span class="grow"></span>
          <button
            class="btn primary lg"
            onclick={confirmGalleryExport}
            disabled={!selectedCount || galleryBusy}
          >
            {galleryBusy ? "导出中…" : `确认导出 ${selectedCount} 张`}
          </button>
        </footer>
      </div>
    {:else if view === "records"}
      <div class="page">
        <header class="bar">
          <h1>导出记录</h1>
          <span class="badge">{exports.length}</span>
        </header>
        <div class="page-body">
          {#if exports.length === 0}
            <div class="placeholder">
              <span class="ph-ico">{@html iconSvg("history")}</span>
              <h2>还没有导出记录</h2>
              <p>去快速模式跑一批,或在画廊确认导出,流水会记在这里。</p>
            </div>
          {:else}
            <section class="panel">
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
            </section>
          {/if}
        </div>
      </div>
    {:else if view === "logs"}
      <div class="page">
        <header class="bar">
          <h1>日志</h1>
          <span class="badge">{log.length} 条</span>
          <span class="grow"></span>
          <button class="btn ghost sm" onclick={clearLog}>清空</button>
        </header>
        <div class="page-body logbody" bind:this={logBody}>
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
      </div>
    {:else}
      <div class="page">
        <header class="bar">
          <h1>设置</h1>
          <span class="grow"></span>
          {#if saved}
            <span class="saved">
              <span class="bi">{@html iconSvg("check")}</span>已保存,立即生效
            </span>
          {/if}
        </header>
        <div class="page-body">
          {#if draft}
            <section class="panel">
              <header class="panel-head">目录</header>
              <div class="panel-body">
                <div class="row">
                  <label>源目录</label>
                  <input readonly value={draft.srcDir} placeholder="快速模式与人工精选共用" />
                  <button class="btn outline" onclick={() => pickDir("src")}>选择…</button>
                </div>
                <div class="row">
                  <label>导出目录</label>
                  <input readonly value={draft.exportDir} placeholder="动图将落在此目录" />
                  <button class="btn outline" onclick={() => pickDir("out")}>选择…</button>
                </div>
                <div class="hint">源目录跨模式共用:这里选一次,快速模式与人工精选同步生效。</div>
              </div>
            </section>
            <section class="panel">
              <header class="panel-head">快速模式参数</header>
              <div class="panel-body">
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
                  <div class="seg" role="group" aria-label="张数策略">
                    <button
                      class="seg-item"
                      class:on={!draft.byLength}
                      onclick={() => draft!.byLength = false}
                    >
                      固定 3 张
                    </button>
                    <button
                      class="seg-item"
                      class:on={draft.byLength}
                      onclick={() => draft!.byLength = true}
                    >
                      按长度递增
                    </button>
                  </div>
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
                    <input type="checkbox" bind:checked={draft.skipBlack} />跳黑帧
                  </label>
                  <label class="inline">
                    <input type="checkbox" bind:checked={draft.findSharpest} />寻最清晰帧
                  </label>
                </div>
                <div class="hint">
                  选段时自动避开开头黑帧、把窗中心挪到 ±0.5s 内最清晰的帧(PRD §6.4);精选模式 F
                  键用同一算法(±1.5s)。
                </div>
                <div class="row">
                  <button class="btn primary" onclick={saveSettings}>保存</button>
                  <button class="btn outline" onclick={resetSettings}>恢复默认</button>
                </div>
              </div>
            </section>
          {/if}
          <section class="panel">
            <header class="panel-head">导出格式</header>
            <div class="panel-body">
              <ul class="samples">
                <li>vivo:同名配对(D13)· JPEG + MP4 · H.264 Constrained Baseline · 双端实况凭据</li>
                <li>苹果实况(HEIC + MOV)与 GCamera 单文件(小米/三星)随后续里程碑接入</li>
              </ul>
            </div>
          </section>
        </div>
      </div>
    {/if}

    {#if ctx}
      <div class="ctx" style={`left:${ctx.x}px;top:${ctx.y}px`}>
        <button
          class="ctx-item"
          onclick={() => {
            const m = ctx!.media;
            closeCtx();
            openPicker(m);
          }}
        >
          进入精选
        </button>
        <button class="ctx-item" onclick={ctxOpenFolder}>打开所在文件夹</button>
      </div>
    {/if}

    {#if toasts.length > 0}
      <div class="toasts">
        {#each toasts as t (t.id)}
          <button class="toast {t.kind}" onclick={() => dismissToast(t.id)}>
            <span class="bi">
              {@html iconSvg(t.kind === "ok" ? "check" : "triangle-alert")}
            </span>{t.msg}
          </button>
        {/each}
      </div>
    {/if}
  </main>
</div>

<style>
  /* ===== 骨架:侧栏 + 主体(OpenCut shell:扁平面板,1px 边框分隔)===== */
  .shell {
    display: flex;
    height: 100vh;
    overflow: hidden;
  }

  aside {
    width: 184px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--card);
    border-right: 1px solid var(--border);
    padding: 10px 8px;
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
    width: 100%;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius-md);
    color: var(--muted-fg);
    font-size: 13px;
    text-align: left;
    transition:
      background 0.1s,
      color 0.1s;
  }

  .nav-item:hover {
    background: var(--accent);
    color: var(--fg);
  }

  .nav-item.active {
    background: var(--accent);
    color: var(--fg);
  }

  .ico {
    display: inline-flex;
    flex: none;
  }

  .ico :global(svg) {
    width: 16px;
    height: 16px;
    display: block;
  }

  .bi {
    display: inline-flex;
    flex: none;
  }

  .bi :global(svg) {
    width: 14px;
    height: 14px;
    display: block;
  }

  .foot {
    border-top: 1px solid var(--border);
    padding: 10px 8px 0;
  }

  .ver {
    font-size: 12px;
    color: var(--muted-fg);
  }

  .foot .sub {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.32);
    margin-top: 2px;
  }

  main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: var(--bg);
  }

  .page,
  .picker {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  /* ===== 页头工具条(OpenCut 面板头:小标题 + 右侧动作)===== */
  .bar {
    flex: none;
    height: 44px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
  }

  .bar h1 {
    font-size: 14px;
    font-weight: 600;
    margin: 0;
  }

  .phtitle {
    max-width: 420px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .grow {
    flex: 1;
  }

  .page-body {
    flex: 1;
    overflow-y: auto;
    padding: 16px 18px 24px;
    min-height: 0;
  }

  .mono {
    font-family: Consolas, monospace;
  }

  .hint {
    color: var(--muted-fg);
    font-size: 12px;
    margin: 6px 0;
  }

  /* ===== 通用元件 ===== */
  .badge {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.75);
    background: var(--secondary);
    border-radius: 999px;
    padding: 2px 8px;
    flex: none;
    line-height: 1.4;
  }

  .badge.dim {
    color: var(--muted-fg);
  }

  .badge.flag {
    background: var(--primary);
    color: #111;
    font-weight: 600;
  }

  .panel {
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
    margin-bottom: 14px;
  }

  .panel-head {
    height: 40px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 14px;
    border-bottom: 1px solid var(--border);
    font-size: 13px;
    font-weight: 500;
  }

  .panel-body {
    padding: 12px 14px;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 8px 0;
    flex-wrap: wrap;
  }

  .row label {
    color: var(--muted-fg);
    min-width: 56px;
    font-size: 13px;
  }

  .row input:not([type="checkbox"]) {
    flex: 1;
    min-width: 240px;
  }

  .row select {
    width: 96px;
  }

  .inline {
    display: flex;
    align-items: center;
    gap: 6px;
    color: rgba(255, 255, 255, 0.78);
    font-size: 13px;
  }

  .samples {
    list-style: none;
    margin: 0 0 6px;
    padding: 0;
    color: rgba(255, 255, 255, 0.62);
    font-size: 12.5px;
    line-height: 2;
  }

  .saved {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--muted-fg);
  }

  /* —— 键帽提示(Concat Kbd 原语)—— */
  .hints {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 14px;
    overflow: hidden;
  }

  .hint-item {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    color: var(--muted-fg);
    white-space: nowrap;
    flex: none;
  }

  .kbd {
    display: inline-flex;
    align-items: center;
    height: 16px;
    padding: 0 5px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    border-bottom-width: 2px;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.05);
    font-family: Consolas, monospace;
    font-size: 10px;
    color: rgba(255, 255, 255, 0.8);
  }

  /* —— 分段控件(Concat SegmentedControl)—— */
  .seg {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 2px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    flex: none;
  }

  .seg-item {
    height: 22px;
    padding: 0 10px;
    border-radius: 4px;
    font-size: 12px;
    color: var(--muted-fg);
    white-space: nowrap;
  }

  .seg-item:hover:not(.on) {
    color: var(--fg);
  }

  .seg-item.on {
    background: var(--secondary);
    color: var(--fg);
  }

  .seg-sm .seg-item {
    height: 18px;
    padding: 0 7px;
    font-size: 11px;
    font-family: Consolas, monospace;
  }

  /* —— Toast(右下瞬时通知)—— */
  .toasts {
    position: fixed;
    right: 16px;
    bottom: 64px;
    z-index: 200;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 8px;
  }

  .toast {
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: 420px;
    background: var(--popover);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 8px 14px;
    font-size: 13px;
    color: var(--fg);
    text-align: left;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
    animation: toast-in 0.18s ease;
  }

  .toast.warn {
    border-color: rgba(255, 255, 255, 0.28);
  }

  .toast.err {
    border-color: rgba(255, 255, 255, 0.4);
    font-weight: 600;
  }

  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }

  /* —— 素材库搜索 —— */
  .search {
    width: 200px;
    height: 26px;
    padding: 0 8px;
    font-size: 12px;
    flex: none;
  }

  .libbar {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 0 0 12px;
  }

  .notice {
    display: flex;
    align-items: center;
    gap: 8px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    background: rgba(255, 255, 255, 0.04);
    border-radius: var(--radius-md);
    padding: 8px 12px;
    margin: 0 0 12px;
    color: rgba(255, 255, 255, 0.8);
    font-size: 13px;
  }

  .dirrow {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 2px 0 14px;
  }

  .dirlab {
    font-size: 12px;
    color: var(--muted-fg);
    flex: none;
  }

  .dirrow input {
    flex: 1;
    min-width: 0;
  }

  .dirrow .btn {
    flex: none;
  }

  .scanrow {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 0 0 12px;
  }

  .scanrow progress {
    flex: 1;
    height: 4px;
  }

  .scann {
    font-size: 12px;
    color: var(--muted-fg);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 420px;
  }

  .secthead {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 16px 0 10px;
  }

  .sectt {
    font-size: 13px;
    font-weight: 600;
  }

  /* ===== 素材卡片 ===== */
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 12px;
  }

  .filmcard {
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
    transition: border-color 0.12s;
    cursor: pointer;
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
    padding: 7px 10px;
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

  /* ===== 空状态(shadcn empty 居中式)===== */
  .placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    min-height: 46vh;
    padding: 40px 16px;
    color: var(--muted-fg);
  }

  .ph-ico {
    width: 48px;
    height: 48px;
    border: 1px solid var(--border);
    background: var(--card);
    border-radius: 12px;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .ph-ico :global(svg) {
    width: 20px;
    height: 20px;
    display: block;
  }

  .placeholder h2 {
    color: rgba(255, 255, 255, 0.85);
    font-size: 15px;
    font-weight: 600;
    margin: 14px 0 0;
  }

  .placeholder p {
    max-width: 440px;
    font-size: 13px;
    line-height: 1.8;
    margin: 6px 0 14px;
  }

  /* ===== 底部动作条 ===== */
  .actionbar {
    flex: none;
    height: 52px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
    border-top: 1px solid var(--border);
    background: var(--card);
  }

  .actionbar .status {
    color: var(--muted-fg);
    font-size: 12px;
  }

  /* ===== 精选编辑器(OpenCut 三段式:头 / 预览+检查器 / 时间线)===== */
  .pmain {
    flex: 1;
    display: flex;
    min-height: 0;
  }

  .vstack {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .videobox {
    flex: 1;
    min-width: 0;
    min-height: 0;
    position: relative;
    background: #000;
    overflow: hidden;
    cursor: grab;
  }

  .videobox:active {
    cursor: grabbing;
  }

  .stage-inner {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    transform-origin: 0 0;
  }

  .stage-fit {
    position: absolute;
    top: 10px;
    right: 10px;
    z-index: 4;
  }

  .videobox video {
    display: block;
    max-width: 100%;
    max-height: 100%;
  }

  /* 预览框下方的走带条(Concat transport 三段式) */
  .transport {
    flex: none;
    height: 40px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    border-top: 1px solid var(--border);
    background: var(--card);
  }

  /* 分隔条(Concat splitter):悬停显线、全长度、命中区外扩 */
  .vsplit {
    width: 8px;
    flex: none;
    position: relative;
    cursor: ew-resize;
  }

  .vsplit::after {
    content: "";
    position: absolute;
    left: 3px;
    top: 8px;
    bottom: 8px;
    width: 2px;
    border-radius: 1px;
    background: var(--primary);
    opacity: 0;
    transition: opacity 0.1s;
  }

  .vsplit:hover::after,
  .vsplit:active::after {
    opacity: 1;
  }

  .hsplit {
    height: 8px;
    flex: none;
    position: relative;
    cursor: ns-resize;
  }

  .hsplit::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 8px;
    right: 8px;
    height: 2px;
    border-radius: 1px;
    background: var(--primary);
    opacity: 0;
    transition: opacity 0.1s;
  }

  .hsplit:hover::after,
  .hsplit:active::after {
    opacity: 1;
  }

  .flist {
    width: 280px;
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--card);
    border-left: 1px solid var(--border);
  }

  .flist-head {
    height: 36px;
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    font-size: 12px;
    color: var(--muted-fg);
  }

  .flist-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .fempty {
    font-size: 12.5px;
    color: var(--muted-fg);
    line-height: 1.8;
    padding: 8px 4px;
  }

  .frow {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px 6px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg);
    cursor: pointer;
    font-size: 12.5px;
    color: rgba(255, 255, 255, 0.78);
  }

  .frow:hover {
    border-color: rgba(255, 255, 255, 0.28);
  }

  .frow.sel {
    border-color: rgba(255, 255, 255, 0.55);
    background: rgba(255, 255, 255, 0.05);
  }

  .frow.junk {
    opacity: 0.45;
  }

  .fidx {
    color: var(--muted-fg);
    flex: none;
  }

  .ftime {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ftime em {
    font-style: normal;
    color: var(--muted-fg);
    font-size: 11px;
    margin-left: 8px;
  }

  .fbtns {
    display: flex;
    gap: 4px;
    flex: none;
  }

  .tlzone {
    flex: none;
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
    background: var(--card);
    overflow: hidden;
  }

  .tbar {
    height: 36px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    border-bottom: 1px solid var(--border);
  }

  .tbar .hint {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin: 0;
  }

  .ttime {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.85);
    flex: none;
    cursor: ew-resize;
    user-select: none;
  }

  .tl-wrap {
    overflow-x: auto;
    overflow-y: hidden;
  }

  .tl-inner {
    position: relative;
  }

  .ruler {
    position: relative;
    height: 22px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
    cursor: pointer;
    user-select: none;
  }

  .tick {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 1px solid rgba(255, 255, 255, 0.16);
    padding: 5px 0 0 4px;
    font-family: Consolas, monospace;
    font-size: 10px;
    color: var(--muted-fg);
    pointer-events: none;
    white-space: nowrap;
  }

  .ruler:active {
    cursor: grabbing;
  }

  .hovline {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 1px dashed rgba(255, 255, 255, 0.45);
    pointer-events: none;
    z-index: 3;
  }

  .hovchip {
    position: absolute;
    top: 2px;
    left: 0;
    transform: translateX(-50%);
    background: var(--popover);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 1px 6px;
    font-size: 10px;
    color: var(--fg);
    white-space: nowrap;
  }

  .track {
    position: relative;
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
    border-color: var(--primary);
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
    background: var(--bg);
    border: 1px solid var(--primary);
    border-bottom: none;
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    padding: 2px 4px 0;
    cursor: grab;
    line-height: 1;
  }

  .flagmark .bi :global(svg) {
    width: 12px;
    height: 12px;
    display: block;
  }

  .flagmark.sel {
    background: var(--primary);
    color: #111;
  }

  .flagmark.junk {
    opacity: 0.4;
  }

  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--primary);
    pointer-events: none;
    z-index: 5;
  }

  .ph-cap {
    position: absolute;
    top: 0;
    left: -5px;
    width: 11px;
    height: 9px;
    background: var(--primary);
    clip-path: polygon(0 0, 100% 0, 50% 100%);
    pointer-events: auto;
    cursor: ew-resize;
  }

  /* ===== 画廊(Screen C)===== */
  .ggrid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 12px;
  }

  .gcard {
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: var(--radius);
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
    border-radius: var(--radius-sm);
    padding: 3px 4px;
    display: flex;
  }

  .gdel {
    position: absolute;
    right: 8px;
    top: 8px;
  }

  /* ===== 记录表 ===== */
  .panel > table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12.5px;
  }

  th {
    text-align: left;
    color: var(--muted-fg);
    font-weight: 500;
    font-size: 12px;
    padding: 9px 14px;
    border-bottom: 1px solid var(--border);
  }

  td {
    padding: 8px 14px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.05);
    color: rgba(255, 255, 255, 0.78);
  }

  tbody tr:hover {
    background: rgba(255, 255, 255, 0.03);
  }

  td.mono {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 340px;
  }

  /* ===== 日志(扁平行 + 发丝分隔)===== */
  .logbody {
    padding: 8px 18px 24px;
  }

  .logline {
    display: flex;
    gap: 12px;
    padding: 3px 0;
    border-bottom: 1px solid rgba(255, 255, 255, 0.04);
    font-family: Consolas, monospace;
    font-size: 12.5px;
    line-height: 1.7;
    color: rgba(255, 255, 255, 0.6);
    word-break: break-all;
  }

  .logline .lt {
    flex: none;
    width: 76px;
    color: rgba(255, 255, 255, 0.3);
  }

  .logline.ok .lm {
    color: var(--fg);
  }

  .logline.warn .lm {
    color: rgba(255, 255, 255, 0.85);
  }

  .logline.err .lm {
    color: var(--fg);
    font-weight: 600;
  }

  /* ===== 右键菜单(shadcn context-menu)===== */
  .ctx {
    position: fixed;
    z-index: 100;
    min-width: 180px;
    background: var(--popover);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 4px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  }

  .ctx-item {
    display: flex;
    align-items: center;
    width: 100%;
    height: 28px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
    color: var(--fg);
    font-size: 13px;
    text-align: left;
  }

  .ctx-item:hover {
    background: var(--accent);
  }
</style>
