<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";

  interface MediaSummary {
    path: string;
    filename: string;
    duration: number;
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

  type View = "quick" | "picker" | "records";

  let view = $state<View>("quick");
  let srcDir = $state("");
  let exportDir = $state("");
  let windowW = $state(3.0);
  let jitter = $state(0.6);
  let byLength = $state(false);
  let maxN = $state(8);
  let mediaCount = $state<number | null>(null);
  let preview = $state<RulePreview | null>(null);
  let exporting = $state(false);
  let progress = $state<Progress>({ done: 0, total: 0, filename: "" });
  let report = $state<ExportReport | null>(null);
  let errMsg = $state("");

  $effect(() => {
    const un = listen<Progress>("export-progress", (e) => {
      progress = e.payload;
    });
    return () => {
      un.then((f) => f());
    };
  });

  async function pickDir(which: "src" | "out") {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir === "string") {
      if (which === "src") srcDir = dir;
      else exportDir = dir;
    }
  }

  function reqArgs() {
    return { srcDir, exportDir, windowW, jitter, byLength, maxN };
  }

  async function doScan() {
    errMsg = "";
    preview = null;
    report = null;
    try {
      mediaCount = (await invoke<MediaSummary[]>("scan_dir", { dir: srcDir })).length;
    } catch (e) {
      errMsg = String(e);
    }
  }

  async function doPlan() {
    errMsg = "";
    preview = null;
    report = null;
    try {
      preview = await invoke<RulePreview>("plan_quick", { req: reqArgs() });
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
      report = await invoke<ExportReport>("export_quick", { req: reqArgs() });
    } catch (e) {
      errMsg = String(e);
    }
    exporting = false;
  }

  async function openOutput() {
    if (report) await invoke("open_dir", { dir: report.outputDir });
  }

  const pct = $derived(
    progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0,
  );
</script>

<div class="shell">
  <aside>
    <div class="brand">
      <div class="logo">T</div>
      <div>
        <div class="name">ToLive</div>
        <div class="tag">动态照片工坊</div>
      </div>
    </div>

    <nav>
      <button class="nav-item" class:active={view === "quick"} onclick={() => (view = "quick")}>
        <span class="ico">⚡</span> 快速模式
      </button>
      <button
        class="nav-item"
        class:active={view === "picker"}
        onclick={() => (view = "picker")}
      >
        <span class="ico">🎯</span> 人工精选 <span class="soon">M3</span>
      </button>
      <button
        class="nav-item"
        class:active={view === "records"}
        onclick={() => (view = "records")}
      >
        <span class="ico">🗂</span> 导出记录 <span class="soon">M2.5</span>
      </button>
    </nav>

    <div class="foot">
      <div class="ver">v0.1.0 · M2.0</div>
      <div class="sub">vivo 同名配对 · D13</div>
    </div>
  </aside>

  <main>
    {#if view === "quick"}
      <div class="page-head">
        <h1>快速模式</h1>
        <div class="sub">无预览 · 规则驱动 · 选三个参数一键到底(PRD §6)</div>
      </div>

      <section class="card">
        <h2>素材</h2>
        <div class="row">
          <label>源目录</label>
          <input readonly placeholder="选择含 DJI 视频的文件夹(递归扫描随 M2.5)" value={srcDir} />
          <button onclick={() => pickDir("src")}>选择…</button>
          <button onclick={doScan} disabled={!srcDir || exporting}>扫描</button>
        </div>
        {#if mediaCount !== null}
          <div class="hint">已扫描 {mediaCount} 个视频 · 仅读元数据,未解码</div>
        {/if}
      </section>

      <section class="card">
        <h2>导出</h2>
        <div class="row">
          <label>导出目录</label>
          <input readonly placeholder="动图将落在此目录" value={exportDir} />
          <button onclick={() => pickDir("out")}>选择…</button>
        </div>
        <div class="row params">
          <label>参数</label>
          <span>窗宽</span>
          <select bind:value={windowW}>
            {#each [2.0, 3.0, 4.0] as w (w)}
              <option value={w}>{w.toFixed(1)}s</option>
            {/each}
          </select>
          <span>抖动 Δ</span>
          <select bind:value={jitter}>
            {#each [0, 0.3, 0.6, 1.0, 1.5] as d (d)}
              <option value={d}>{d.toFixed(1)}s</option>
            {/each}
          </select>
          <label class="inline">
            <input type="checkbox" bind:checked={byLength} /> 按长度递增
          </label>
          {#if byLength}
            <span>封顶</span>
            <select bind:value={maxN}>
              {#each [3, 4, 5, 6, 7, 8, 9, 10, 11, 12] as n (n)}
                <option value={n}>{n}</option>
              {/each}
            </select>
          {/if}
          <span class="grow"></span>
          <button class="primary" onclick={doPlan} disabled={!srcDir || exporting}>
            规则预览
          </button>
          <button class="primary" onclick={doExport} disabled={!srcDir || !exportDir || exporting}>
            开始导出
          </button>
        </div>
      </section>

      {#if errMsg}
        <div class="card error">⚠ {errMsg}</div>
      {/if}

      {#if preview}
        <section class="card">
          <h2>规则预览</h2>
          <div class="stats">
            <div class="stat">
              <div class="num accent">{preview.clipletTotal}</div>
              <div class="lab">预计生成(张)</div>
            </div>
            <div class="stat">
              <div class="num">{preview.normal}</div>
              <div class="lab">正常视频</div>
            </div>
            <div class="stat">
              <div class="num warn">{preview.skipped.length}</div>
              <div class="lab">跳过(&lt;3s)</div>
            </div>
            <div class="stat">
              <div class="num warn">{preview.degraded.length}</div>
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
              <span class="ok">✓</span> {report.ok} 张导出成功{:else}
              <span class="warn">⚠</span> {report.ok} 张成功 · {report.failed.length} 张失败{/if}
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
        <p>时间轴 J/K/L 逐帧、落旗标窗、标废段、tolive.json 持久化,然后批量进画廊导出。</p>
      </div>
    {:else}
      <div class="page-head">
        <h1>导出记录</h1>
        <div class="sub">SQLite 库(PRD §10.1)· 可复查、可重试、可反悔</div>
      </div>
      <div class="placeholder">
        <div class="ph-icon">🗂</div>
        <h2>随 M2.5 里程碑到来</h2>
        <p>library.db 落地后,这里按日期/设备列出历史导出,支持失败项一键重试。</p>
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
    width: 224px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: #0d0d10;
    border-right: 1px solid rgba(255, 255, 255, 0.07);
    padding: 18px 12px 14px;
  }

  .brand {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 4px 8px 20px;
  }

  .logo {
    width: 34px;
    height: 34px;
    border-radius: 8px;
    background: #f2f2f2;
    color: #000;
    font-weight: 700;
    font-size: 18px;
    display: grid;
    place-items: center;
  }

  .name {
    font-size: 17px;
    font-weight: 700;
    letter-spacing: 0.5px;
    color: #fff;
  }

  .tag {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.4);
    margin-top: 1px;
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
    padding: 26px 30px 40px;
    background: #0a0a0c;
  }

  .page-head {
    margin-bottom: 18px;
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

  .params span {
    color: rgba(255, 255, 255, 0.45);
    font-size: 13px;
  }

  .params .inline {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    color: rgba(255, 255, 255, 0.75);
  }

  .params select {
    width: 84px;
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

  .stat .num.accent {
    color: #fff;
  }

  .stat .num.warn {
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

  .ok {
    color: #fff;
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
    max-width: 420px;
    font-size: 13px;
    line-height: 1.8;
  }

  progress {
    width: 100%;
    height: 8px;
  }
</style>
