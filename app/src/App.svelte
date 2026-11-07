<script lang="ts">
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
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
  interface SampleRow {
    filename: string;
    duration: number;
    centers: number[];
  }
  interface RulePreview {
    mediaTotal: number;
    skipped: string[];
    degraded: string[];
    normal: number;
    clipletTotal: number;
    samples: SampleRow[];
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
  }

  type View = "quick" | "picker" | "records" | "settings";

  let view = $state<View>("quick");
  let settings = $state<Settings | null>(null);
  let draft = $state<Settings | null>(null);
  let saved = $state(false);
  let cards = $state<MediaCard[]>([]);
  let scanning = $state(false);
  let scanProgress = $state<Progress>({ done: 0, total: 0, filename: "" });
  let preview = $state<RulePreview | null>(null);
  let exporting = $state(false);
  let progress = $state<Progress>({ done: 0, total: 0, filename: "" });
  let report = $state<ExportReport | null>(null);
  let exports = $state<ExportRow[]>([]);
  let errMsg = $state("");
  let lastScanned = $state("");

  $effect(() => {
    const un = listen<Progress>("export-progress", (e) => {
      progress = e.payload;
    });
    const un2 = listen<Progress>("scan-progress", (e) => {
      scanProgress = e.payload;
    });
    return () => {
      un.then((f) => f());
      un2.then((f) => f());
    };
  });

  // 启动即载入设置
  $effect(() => {
    invoke<Settings>("get_settings")
      .then((s) => (settings = s))
      .catch((e) => (errMsg = String(e)));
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

  async function loadSettings() {
    try {
      settings = await invoke<Settings>("get_settings");
    } catch (e) {
      errMsg = String(e);
    }
  }

  /// 选目录 = 直接写设置(源目录跨模式共用,选一次两边生效)
  async function pickDir(which: "src" | "out") {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir !== "string" || !settings) return;
    const next = { ...settings, [which === "src" ? "srcDir" : "exportDir"]: dir };
    try {
      settings = await invoke<Settings>("save_settings", { settings: next });
      saved = false;
    } catch (e) {
      errMsg = String(e);
    }
  }

  async function doScan() {
    const dir = settings?.srcDir;
    if (!dir) return;
    errMsg = "";
    preview = null;
    report = null;
    cards = [];
    scanning = true;
    scanProgress = { done: 0, total: 0, filename: "" };
    try {
      cards = await invoke<MediaCard[]>("scan_dir", { dir });
    } catch (e) {
      errMsg = String(e);
    }
    scanning = false;
  }

  async function doPlan() {
    errMsg = "";
    preview = null;
    report = null;
    try {
      preview = await invoke<RulePreview>("plan_quick");
    } catch (e) {
      errMsg = String(e);
    }
  }

  async function doExport() {
    errMsg = "";
    report = null;
    exporting = true;
    progress = { done: 0, total: preview?.clipletTotal ?? 0, filename: "" };
    try {
      report = await invoke<ExportReport>("export_quick");
    } catch (e) {
      errMsg = String(e);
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
    } catch (e) {
      errMsg = String(e);
    }
  }

  async function resetSettings() {
    try {
      settings = await invoke<Settings>("reset_settings");
      draft = { ...settings };
      saved = true;
    } catch (e) {
      errMsg = String(e);
    }
  }

  const pct = $derived(
    progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0,
  );
  const scanPct = $derived(
    scanProgress.total > 0
      ? Math.round((scanProgress.done / scanProgress.total) * 100)
      : 0,
  );
</script>

<div class="shell">
  <aside>
    <nav>
      <button class="nav-item" class:active={view === "quick"} onclick={() => (view = "quick")}>
        <span class="ico">⚡</span> 快速模式
      </button>
      <button class="nav-item" class:active={view === "picker"} onclick={() => (view = "picker")}>
        <span class="ico">🎯</span> 人工精选 <span class="soon">M3</span>
      </button>
      <button
        class="nav-item"
        class:active={view === "records"}
        onclick={() => (view = "records")}
      >
        <span class="ico">🗂</span> 导出记录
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
    {#if view === "quick"}
      <div class="page-head">
        <h1>快速模式</h1>
        <div class="sub">无预览 · 规则驱动 · 选目录,一键导出(PRD §6)</div>
      </div>

      <section class="card">
        <h2>导出</h2>
        <div class="row">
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
          <div class="hint">
            整理素材库 {scanProgress.done}/{scanProgress.total} · {scanPct}% ·
            <span class="mono">{scanProgress.filename}</span>
          </div>
        {:else if cards.length > 0}
          <div class="hint">已入库 {cards.length} 个视频 · 导出不依赖整理进度</div>
        {/if}
        {#if settings && settings.srcDir && !settings.exportDir}
          <div class="hint">⚠ 尚未设置导出目录——在「设置」中选择一次即可</div>
        {/if}
        <div class="row">
          <span class="grow"></span>
          <button onclick={doPlan} disabled={scanning || exporting || !settings?.srcDir}>
            规则预览
          </button>
          <button
            class="primary"
            onclick={doExport}
            disabled={
              scanning || exporting || !settings?.srcDir || !settings?.exportDir
            }
          >
            开始导出
          </button>
        </div>
      </section>

      {#if errMsg}
        <div class="card error">⚠ {errMsg}</div>
      {/if}

      {#if cards.length > 0}
        <section class="card">
          <h2>素材库({cards.length})</h2>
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
                  <span class="badge">{m.duration.toFixed(1)}s</span>
                  {#if m.lrf}<span class="badge dim">LRF</span>{/if}
                </div>
              </div>
            {/each}
          </div>
        </section>
      {/if}

      {#if preview}
        <section class="card">
          <h2>规则预览</h2>
          <div class="stats">
            <div class="stat">
              <div class="num">{preview.clipletTotal}</div>
              <div class="lab">预计生成(张)</div>
            </div>
            <div class="stat">
              <div class="num">{preview.normal}</div>
              <div class="lab">正常视频</div>
            </div>
            <div class="stat">
              <div class="num dim">{preview.skipped.length}</div>
              <div class="lab">跳过(&lt;3s)</div>
            </div>
            <div class="stat">
              <div class="num dim">{preview.degraded.length}</div>
              <div class="lab">已降级为 1 张</div>
            </div>
          </div>
          <ul class="samples">
            {#each preview.samples as s (s.filename)}
              <li>
                <code>{s.filename}</code> {s.duration.toFixed(1)}s →
                {s.centers.length} 张 @ {s.centers.map((c) => c.toFixed(1)).join(" / ")}s
              </li>
            {/each}
          </ul>
        </section>
      {/if}

      {#if exporting}
        <section class="card">
          <h2>导出中… {progress.done}/{progress.total} · {pct}%</h2>
          <progress max={progress.total} value={progress.done}></progress>
          <div class="hint mono">{progress.filename}</div>
        </section>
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
      <div class="page-head">
        <h1>人工精选</h1>
        <div class="sub">Mimo 手感 · 时间轴打点 · 跨视频批量交付(PRD §7)</div>
      </div>
      <div class="placeholder">
        <div class="ph-icon">🎯</div>
        <h2>随 M3 里程碑到来</h2>
        <p>
          与快速模式共用源目录:{settings?.srcDir || "(未选择)"}——选一次,两边生效。
        </p>
        <p>时间轴 J/K/L 逐帧、落旗标窗、标废段、tolive.json 持久化,然后批量进画廊导出。</p>
      </div>
    {:else if view === "records"}
      <div class="page-head">
        <h1>导出记录</h1>
        <div class="sub">SQLite 库(PRD §10.1)· 最近 50 条 · 可复查</div>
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
                  <td class="mono">{new Date(x.createdAt * 1000).toLocaleString("zh-CN", { hour12: false })}</td>
                  <td class="mono" title={x.exportPath}>{x.mediaFilename}</td>
                  <td class="mono">T{x.centerT.toFixed(3)}</td>
                  <td class="mono">{x.windowW.toFixed(1)}s</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </section>
    {:else}
      <div class="page-head">
        <h1>设置</h1>
        <div class="sub">目录与导出参数 · 保存后立即生效 · 重启保留,恢复默认才回厂(PRD §14.1)</div>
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
  </main>
</div>

<style>
  .shell {
    display: flex;
    height: 100vh;
    overflow: hidden;
  }

  aside {
    width: 200px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: #0d0d10;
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

  .sub {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.28);
    margin-top: 2px;
  }

  main {
    flex: 1;
    overflow-y: auto;
    padding: 24px 28px 40px;
    background: #0a0a0c;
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

  .page-head .sub {
    color: rgba(255, 255, 255, 0.45);
    font-size: 12px;
    margin-top: 5px;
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

  .params span,
  .card > .row span {
    color: rgba(255, 255, 255, 0.45);
    font-size: 13px;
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

  .grow {
    flex: 1;
  }

  .hint {
    color: rgba(255, 255, 255, 0.4);
    font-size: 12px;
    margin-top: 6px;
  }

  .mono {
    font-family: Consolas, monospace;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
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

  .stats {
    display: flex;
    gap: 12px;
    margin-bottom: 12px;
    flex-wrap: wrap;
  }

  .stat {
    flex: 1;
    min-width: 130px;
    background: rgba(255, 255, 255, 0.04);
    border-radius: 10px;
    padding: 12px 14px;
  }

  .stat .num {
    font-size: 22px;
    font-weight: 700;
    color: #fff;
  }

  .stat .num.dim {
    color: rgba(255, 255, 255, 0.45);
  }

  .stat .lab {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.45);
    margin-top: 2px;
  }

  .samples {
    list-style: none;
    margin: 0;
    padding: 0;
    color: rgba(255, 255, 255, 0.62);
    font-size: 13px;
    line-height: 2;
  }

  .samples code {
    color: rgba(255, 255, 255, 0.85);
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
</style>
