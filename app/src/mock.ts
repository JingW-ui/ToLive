// 浏览器 UI 手感验证装置:?mock 时注入假 Tauri IPC(不进 release 逻辑,
// 仅 vite dev/build 的动态分支;无视频帧,但时间轴/transport/分隔条可全交互)。
// 用法:pnpm dev 后开 http://localhost:5173/?mock
const CARDS = [
  { id: 1, path: "C:\\v\\DJI_0001.MP4", filename: "DJI_0001.MP4", duration: 45.2, lrf: true, poster: "" },
  { id: 2, path: "C:\\v\\DJI_0002.MP4", filename: "DJI_0002.MP4", duration: 2707.9, lrf: true, poster: "" },
  { id: 3, path: "C:\\v\\DJI_0003.MP4", filename: "DJI_0003.MP4", duration: 12.4, lrf: false, poster: "" },
];
const FLAGS = [
  { id: "f1", center_t: 10, start_t: 8.5, end_t: 11.5, cover_from: "center", jitter_applied: 0, marked_junk: false },
  { id: "f2", center_t: 30.5, start_t: 29, end_t: 32, cover_from: "center", jitter_applied: 0, marked_junk: false },
];

const SETTINGS = {
  srcDir: "D:\\DCIM\\DJI_001",
  exportDir: "D:\\out",
  windowW: 3,
  jitter: 0,
  byLength: false,
  maxN: 3,
  skipBlack: true,
  findSharpest: true,
  recursiveScan: true,
  ffmpegDir: "",
};

let seq = 100;

(self as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
  transformCallback: (cb: unknown) => cb,
  convertFileSrc: (p: string, protocol = "asset") =>
    `http://${protocol}.localhost/${encodeURIComponent(p)}`,
  metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
  plugins: {},
  invoke: (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case "get_settings":
      case "save_settings":
      case "reset_settings":
        return Promise.resolve(SETTINGS);
      case "scan_dir":
        return Promise.resolve(CARDS);
      case "probe_media":
        return Promise.resolve({
          duration: (args?.src as string).includes("0002") ? 2707.9 : 45.2,
          fps: 30,
          width: 1920,
          height: 1080,
          lrfPath: null,
        });
      case "load_flags":
        return Promise.resolve((args?.src as string).includes("0001") ? FLAGS : []);
      case "save_flags":
        return Promise.resolve(null);
      case "all_flags":
        return Promise.resolve([]);
      case "recent_exports":
        return Promise.resolve([]);
      case "find_sharpest":
        return Promise.resolve([(args?.center as number) + 0.2, 1234]);
      case "export_cliplet":
        return Promise.resolve(`D:\\out\\clip_${++seq}.mp4`);
      case "open_dir":
        return Promise.resolve(null);
      case "check_tools":
        return Promise.resolve({
          ffmpeg: "C:\\mock\\ffmpeg.exe",
          ffprobe: "C:\\mock\\ffprobe.exe",
          source: "PATH",
          version: "7.0.2-mock",
        });
      default:
        console.info("[mock] invoke", cmd, args);
        return Promise.resolve(null);
    }
  },
};
