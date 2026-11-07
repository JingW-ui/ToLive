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
</script>

<main>
  <header>
    <h1>ToLive</h1>
    <span class="mode">快速模式 · vivo 配对(H.264 Baseline)</span>
  </header>

  <section class="card">
    <div class="row">
      <label>源目录</label>
      <input readonly placeholder="选择含 DJI 视频的文件夹(递归扫描 M2.5)" value={srcDir} />
      <button onclick={() => pickDir("src")}>选择…</button>
      <button onclick={doScan} disabled={!srcDir || exporting}>扫描</button>
    </div>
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
      <button class="primary" onclick={doPlan} disabled={!srcDir || exporting}>规则预览</button>
      <button class="primary" onclick={doExport} disabled={!srcDir || !exportDir || exporting}>
        开始导出
      </button>
    </div>
    {#if mediaCount !== null}
      <div class="hint">已扫描 {mediaCount} 个视频(仅读元数据,未解码)</div>
    {/if}
  </section>

  {#if errMsg}
    <div class="card error">⚠ {errMsg}</div>
  {/if}

  {#if preview}
    <section class="card">
      <h2>
        扫描:{preview.mediaTotal} 个视频 · 预计生成 {preview.clipletTotal} 张
        {#if preview.skipped.length > 0}· 跳过 &lt;3s:{preview.skipped.length}{/if}
        {#if preview.degraded.length > 0}· 已降级为 1 张:{preview.degraded.length}{/if}
      </h2>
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
      <h2>导出中… {progress.done}/{progress.total}</h2>
      <progress max={progress.total} value={progress.done}></progress>
      <div class="hint mono">{progress.filename}</div>
    </section>
  {/if}

  {#if report}
    <section class="card">
      <h2>
        {#if report.failed.length === 0}✓ {report.ok} 张导出成功{:else}⚠ {report.ok} 张成功 ·
          {report.failed.length} 张失败{/if}
      </h2>
      {#if report.failed.length > 0}
        <ul class="samples">
          {#each report.failed as f (f)}
            <li class="bad">{f}</li>
          {/each}
        </ul>
      {/if}
      <div class="row">
        <button class="primary" onclick={openOutput}>📁 打开导出目录</button>
      </div>
    </section>
  {/if}

  <footer>
    M2.0 · 快速模式端到端 · 精选模式 / SQLite 库 / 缩略胶片条随 M2.5-M3 落地 ·
    导出格式:vivo 同名配对(D13)
  </footer>
</main>

<style>
  main {
    max-width: 980px;
    margin: 0 auto;
    padding: 20px 24px 40px;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 12px;
    margin-bottom: 14px;
  }
  h1 {
    font-size: 22px;
    margin: 0;
    letter-spacing: 0.5px;
  }
  .mode {
    color: #8fa2c7;
    font-size: 12px;
  }
  .card {
    background: #1b1f2a;
    border: 1px solid #2c3345;
    border-radius: 12px;
    padding: 14px 16px;
    margin-bottom: 14px;
  }
  .card h2 {
    font-size: 15px;
    margin: 0 0 10px;
    color: #dbe4f5;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 8px 0;
    flex-wrap: wrap;
  }
  .row label {
    color: #8fa2c7;
    min-width: 56px;
  }
  .row input {
    flex: 1;
    min-width: 240px;
  }
  .params span {
    color: #8fa2c7;
  }
  .params .inline {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    color: #c9d4ea;
  }
  .params select {
    width: 84px;
  }
  .grow {
    flex: 1;
  }
  .hint {
    color: #7f8aa3;
    font-size: 12px;
    margin-top: 6px;
  }
  .mono {
    font-family: Consolas, monospace;
  }
  .samples {
    list-style: none;
    margin: 0;
    padding: 0;
    color: #aab6cf;
    font-size: 13px;
    line-height: 1.9;
  }
  .samples code {
    color: #d6b35c;
  }
  .bad {
    color: #e08a8a;
    word-break: break-all;
  }
  .error {
    border-color: #6e3a3a;
    background: #2a1d1f;
    color: #e0a9a9;
  }
  progress {
    width: 100%;
    height: 10px;
  }
  footer {
    color: #5d6678;
    font-size: 12px;
    text-align: center;
    margin-top: 24px;
  }
</style>
