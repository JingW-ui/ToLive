# ToLive Android 版 · v1 需求对齐(待确认)

> 状态:**已确认并交付**(2026-11-16):两步并为一步推进,其余按本档默认执行;落地记录见 dev-decisions.md D31。
> 目标:用 Dart/Flutter 基于桌面版 ToLive 重构安卓版,专用于 **vivo S15** 上把
> DJI 相机素材快速导出为动态照片。环境参考 Holter(Flutter 3.47.9 + SDK H:\Android\Sdk
> + 模拟器 Holter_Pixel),相机连接参考 osmosis(免 DJI SDK,BLE+WiFi 直连)。

## 1. 范围(v1)

- **只做快速模式**:扫描 → 自动选段(quick_pick 算法同桌面版)→ 切窗导出 → 写入相册。
- 人工精选(时间轴旗标 UI)不进 v1,记 v2。
- Apple 实况(M5)不进 v1,与桌面版口径一致。
- 导出格式沿用 **D13 vivo 同名配对**:同名 JPEG + MP4(H.264),写 MediaStore
  DCIM,vivo 相册识别为实况照片。**vivo S15 真机验证是 v1 验收的一部分。**

## 2. 分两步走(推荐,待确认)

- **Step A · 本地管线**(模拟器即可全链路):手机本地素材库 → 封面网格(D27 海报
  模型)→ 选段 → 切窗导出 → 相册。验收:模拟器全流程 + 真机相册识别实况。
- **Step B · 相机直连**:嵌 osmosis Kotlin 核心层(ble/duml/camera/net)为插件,
  Dart 侧 API:扫描/配对/浏览/下载/抽帧;下载完直接进 Step A 管线。
- 两步都交付后才算 v1 完整;任一步可独立验收。

## 3. 架构与关键决策(默认按此执行)

| 决策点 | 结论 | 理由 |
|---|---|---|
| 工程 | ToLive 仓库下 `mobile/`(Flutter,包名 com.tolive.app) | 与桌面版同仓,算法对齐可互测 |
| 选段算法 | quick_pick.rs → Dart 移植,逐条对拍桌面版 | 纯逻辑单测,Rust/Dart 双实现同输入同输出 |
| 像素探针 | Kotlin 插件:MediaCodec 解码指定时刻帧 → RGBA 交 Dart;亮度/拉普拉斯数学在 Dart | 数学可单测,解码走系统硬解,无第三方重依赖 |
| 封面 | D27 模型:取帧时刻 min(0.25T,2s)、480px、缓存目录 | 与桌面版口径一致 |
| 切窗 | v1 用**关键帧对齐流复制**(osmosis 已验证路线,零转码最快) | 窗口边界贴 GOP;若 vivo 端有问题,回退 MediaCodec 重编码(桌面版语义) |
| 相机层 | 复用 osmosis Kotlin core(不翻译 Dart) | BLE 时序/DUML/CRC 是硬件验证过的,重写风险大 |
| UI | 手机竖屏三页:素材库 / 导出进行 / 记录 | 对齐"快速导出"诉求,尽量少 |

## 4. 开放项(需用户答复)

1. **相机型号**:osmosis 硬件验证 = Action 5 Pro / 6、Pocket 3/4、Nano;
   Action 3/4 及更早只有参考实现 → 若是后者,Step B 需真机调协议,周期+风险上浮。
2. 确认第 2 节分步与第 3 节默认决策是否接受。

## 5. 需要用户提供(Step A 后期)

- vivo S15 真机 + USB 调试(开发者选项),用于:实况识别验收、性能实测、WiFi 直连调试。
- 若走直连:相机恢复一次配对状态以测试首连。
