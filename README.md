# ToLive

把运动相机里"舍不得删、又找不到那个瞬间"的视频,变成手机相册里能长按播放的动态照片。
开源桌面软件 · Windows 10/11 · 单机离线 · v1 设备范围:DJI Action 系列 + Pocket 系列。

## 文档

- [docs/PRD.md](docs/PRD.md) — 产品需求文档 v0.3-rc2(规格冻结,以此为准)
- [docs/dev-decisions.md](docs/dev-decisions.md) — 开发期决策记录(ADR;Q1–Q4 已拍板)
- [docs/dataset-survey.md](docs/dataset-survey.md) — 样本数据勘察(D:\DCIM\DJI_001,Action 4 实拍 113 组)
- [docs/codec-bench.md](docs/codec-bench.md) — CRF benchmark 模板(开发期回填,§9.5)

## 技术栈

Tauri 2 + Rust workspace + Svelte 5 + TypeScript + Vite(dev-decisions D3);FFmpeg/ffprobe 以外部进程调用(开源版自备,发行版内置)。

## 仓库布局

```
crates/tolive-core   # 纯逻辑层:快速选段算法(M1 ✅ 20 单测);扫描、mp4/djmd 元数据、缩略图调度(M2.5)
crates/tolive-mp     # 动态照片合成器:vivo 配对(M1.5 ✅ 真机通过)/ GCamera 单文件 / ffmpeg 进程封装
src-tauri            # Tauri 2 桌面壳(M2.0 ✅ 快速模式端到端:扫描→规则预览→导出)
app                  # Svelte 5 + Vite 前端(快速模式单屏)
docs/                # PRD、决策记录、勘察报告、benchmark 模板
```

## 开发环境(本机,2026-11-07 就绪)

- Rust 1.94 stable(`x86_64-pc-windows-msvc`)+ VS C++ 工具 + WebView2
- Node 22.19 + pnpm 11.9
- FFmpeg 7.0.2(含 libx264 / libx265 / NVENC·AMF·QSV 硬件编码器)
- ExifTool(可选,winget)
