# 开发期决策记录(ADR)

> PRD 规格冻结在 v0.3-rc2。开发中的规格澄清、实现决策记录在此,积累后随 v0.4 一次性回填 PRD。

## D1 · 固定 3 张的退化阶梯(2026-11-07,用户拍板)

**决策**:固定 3 张模式下,装不下 3 个窗(T < 3W)直接退化为 **1 张**,不做「先试 2 张」的阶梯降级。

**依据**:Q1 用户答复「1张」;PRD §6.3 的 5s→1 张示例。

**实现**:`CountMode::Fixed3` → `n = if t < 3W { 1 } else { 3 }`,产出标 `degraded = true`(计入「已降级」清单)。按长度递增模式永不报 degraded。

## D2 · LRF / MJPEG 代理感知纳入 v1(用户拍板)

- 扫描时把 `.LRF` 配对为代理文件,**不作为 Media 展示**;
- 预览取帧优先级:**正片内嵌 MJPEG 轨(每帧即 JPEG,零解码)> LRF > 正片**(样本勘察证实两者与正片帧级对齐,见 dataset-survey.md);
- 无代理的第三方 MP4 走正片慢路径。

PRD §5.1 / §11 随 v0.4 增补。

## D3 · 前端框架:Svelte 5 + TypeScript + Vite(用户拍板)

Tauri 2 壳不变;理由:无 vdom、包体小,时间轴拖拽/逐帧等高频交互手感更好。

## D4 · 真机认证矩阵(用户拍板 + 缺口标记)

- **vivo S15**(OriginOS):安卓档首发认证机,对应 PRD T1 的「中端 S 系列」;
- **iPhone 11**(iOS 17+):苹果档达标机,满足 §14.4 的 30/30 门槛;
- **缺口:无小米真机**。§14.3 的澎湃OS 30/30 暂无法自测 → 对策:按 §9.2.2 兜底轨完整实现(保留 v1 字段、靠 offset 精确定位、不加 1×1 黑帧 padding),M1.5 先过 vivo 真机 + 纸面 fuzz,小米真机通过社区/朋友补测,不阻塞发版节奏但发布说明需如实标注。

## D5 · 算法澄清:张数与锚点以验收值为准

PRD 内部存在两处数值矛盾,裁定如下:

1. **按长度递增的张数公式**:§6.2 写 `floor(T/12)+1`(60s → 6),但 §14.1 验收与 §6.3 表均为 **60s → 5**。`ceil(T/12)` 可同时满足全部已公布数值(15→2、30→3、60→5、300→25→封顶8、10→1)→ **实现取 `clamp(ceil(T/12), 1, max_n)`**,§6.2 公式随 v0.4 修订。
2. **锚点位置**:§6.2 公式(20%~80% 均匀铺)与 §6.3 部分示例不一致(60s 示例 13.2 应为 12.0;15s 示例 3.9/11.1 应为 3.0/12.0);§6.5 的 47s 示例(9.4/23.5/37.6)与公式一致,且 §14.1 只验收张数不验收锚点 → **以 §6.2 公式为准**,§6.3 示例数值随 v0.4 修订。

## D6 · 抖动落窗的 clamp 细化

§14.1 同时要求「center ∈ [锚点−Δ, 锚点+Δ]」「center ∈ [W/2+0.2, T−W/2−0.2]」「窗不越界」。对 T=9(锚点 7.2 + Δ=0.6 = 7.8 > 5.8)前两条**数学上不可同时成立**,是 PRD 内部矛盾。

**裁定**:实现取 §6.2 安全区间与 ±Δ 界的**交集**——`center = clamp(a+j, [max(W/2, a−Δ), min(T−W/2, a+Δ)])`,交集为空时退回安全区间 clamp。硬不变量为「窗不越界 + ±Δ 界」;字面 0.2 边距随 v0.4 修订验收措辞。

## D7 · T < W 时窗收缩

PRD 只跳过 T<3.0;当 3.0 ≤ T < W(如 W=4、T=3.5)时窗装不下 → **整条收缩为窗**(`window_w = T`,center = T/2,计 degraded)。T=W 为单点窗,不报错。

## D8 · 跳黑帧语义

- 触发:开头 2s 平均亮度 < 0.08(8bit 归一);
- 动作:对每个候选 center,**仅当 center 低于「首个亮度正常点」时右移**到该点(只右移、不左移);
- 搜索范围 [0, T×0.45],步进 0.1s、采样跨度 0.2s;范围内无正常点则不动(不瞎推);
- 保证 cover(= center 帧)不落在黑帧上;窗宽与窗界不变。

## D9 · 寻最清晰帧语义

- ±R(R 默认 0.5s,精选模式可放宽 1.5s)内等距采 7 帧,取拉普拉斯方差峰;
- 移动条件(三选一不满足即保持原 center):峰值 ≥ `SHARP_MIN_VARIANCE`(默认 60,0-255 尺度,滤静止画面);峰值**严格优于** center 帧方差(平峰不挪);峰不在 center 本身;
- 命中后 center 移至峰位(仍受 ±R 与安全区间约束),`cover_from = sharpest`,flags bit1 置位,精选模式可 Ctrl+Z 撤回;
- 绝对阈值 60 为开发期基准,M6 与 CRF benchmark 一起校准。

## D10 · 安卓档 XMP 双轨字段映射(2026-11-07,M1.5 落地依据)

对照 petrvys/MotionPhoto2(Samsung S23U 仿真,经源码常量核实)与 Android motion-photo-format 规范:

- 命名空间:GCamera `http://ns.google.com/photos/1.0/camera/`、Container `http://ns.google.com/photos/1.0/container/`、Item **`http://ns.google.com/photos/1.0/container/item/`**(是 `item/`,不是 component);mpv2 的 Item 属性(Mime/Semantic/Length/Padding)直接挂在 `rdf:li` 上。
- 主轨(v2):`GCamera:MotionPhoto=1`、`MotionPhotoVersion=1`、`MotionPhotoPresentationTimestampUs=-1`;兼容轨(v1):同 ns 的 `MicroVideo=1 / MicroVideoVersion=1 / MicroVideoOffset=<视频段字节数,语义勘误见 D11>`(EOF 回退到视频起点的距离,vivo 主读)。
- PRD §9.2.1 字面的 motionphoto 命名空间(`…/1.0/motionphoto/`)作为额外兼容组一并写入(grep 型读取端兜底)。
- mpv2 清单:Primary `Item:Length="0"`(Samsung 习惯);视频 li `Item:Length=<视频字节数>`、`Item:Mime="video/mp4"`、`Item:Semantic="MotionPhoto"`;全部 `Item:Padding="0"`,视频紧跟 JPEG EOI——不加 1×1 黑帧、不加对齐填充(§9.2.2 小米探针约束)。
- 三处数值以 10 字节 ASCII 占位符进模板、按实测字节数原位等宽替换,「封面长度取决于 XMP 长度、XMP 又要写 offset」的时序矛盾由此消除(合成自算,非脚本拼接)。

## D11 · MicroVideoOffset 语义勘误(2026-11-07,M1.5 fuzz 自检暴露)

PRD §9.2.1 / §14.3 写「`MicroVideoOffset` 必须等于封面 JPEG 的实际字节数」——与 Google MicroVideo 规范相反。规范语义:offset 是**从文件尾回退到视频起点的距离**,等于**追加视频段的字节数**(本实现零 padding,二者严格相等);相册按 `video_start = file_size − MicroVideoOffset` 定位。若按 PRD 字面写成封面长度,回退定位会落进视频内部,真机表现为「长按无反应/黑屏」。依据:Android Motion Photo Format(GCamera/MicroVideo)规范语义;lutao043/MotionPhotoConverter README 的「两条定位规则」描述(MVIMG 尾部回退规则从 EOF 起算);合成器 fuzz 的 compose/split 自洽性检查在 PRD 语义下必然失败(NoEoi)。

**裁定**:实现按规范写 `offset = 视频段字节数`;`split_motion_photo_jpg` 的回退定位与之自洽;fuzz 断言改为 `offset == video_len`;PRD §9.2.1 / §14.3 的措辞随 v0.4 修订。真机验证(vivo S15)以此语义为准。

## D12 · 真机 round1:vivo S15 全静态,分析与 v2 措施(2026-11-07)

**现象**:v1 验证包(9 张,HEVC passthrough)在 vivo S15 相册全部只显示静态图,无一可长按播放。全量失败指向**识别层**,而非个别样本编码。

**嫌疑按序**:
1. **offset 前导零补齐**(`0008483766`):10 字节占位符等宽替换的副产品;若读取端按 base-0 解析数字,前导零被判为八进制、遇 8/9 解析失败 → 视为无视频。真机/参考实现一律写无填充十进制。
2. vivo 相册的实际识别依据与公开格式(GCamera/mpv2)存在私有差异(如 XMP 属性形式、前缀字面量、私有标记):需 **vivo 相机自产动态照片**做字节级对照(`examples/inspect_motion_photo.rs` 为对照工具)。
3. 内嵌 HEVC 在动图播放管线的兼容性:H.264 对照组留待 round2(单变量 bisect)。

**v2 措施(仅动嫌疑 1,单变量)**:删除占位符机制——D11 勘误后 offset = 视频段长度,合成前已知,XMP 直接写**无填充十进制**。重新生成 v2 验证包。

**对照样本征集**:请用户用 vivo 相机开「动态照片」拍一张,USB 拷到 PC(目录待定),用 inspect 工具做字节级 diff,以真机格式为准修正 XMP。

## D13 · vivo 格式地面真值:Mimo 同款「同名配对 + vivo 凭据」(2026-11-07)

v2 包(单文件 GCamera,无填充 offset)在 vivo S15 相册仍 9/9 全静态。用户随后提供两份参考样本,给出决定性答案:

1. **vivo 相机自产动态照片**(IMG_20261107_214050.jpg):JPEG 内**无视频、无 XMP**,EOI 后带 `vivo{JSON}` + `cameralbum` 凭据,JSON 含 `com.android.camera.livephoto` ID(28 字符:`18位纳秒级时间戳 + e + 9个0`)、`version:2012`、`takenmodel:"vivo S15"` 等键;`module: live_photo` 写在 Exif。视频不在本文件内(相册库配对)。
2. **DJI Mimo 导出**(S15 相册可播放的已知良好行为,即 ToLive 要对齐的交付形态):**JPEG + MP4 同名配对,不是单文件 append**:
   - JPEG = 普通封面 + EOI 后追加 **144 字节凭据**:`vivo{"com.android.camera.livephoto":"<28位ID>","version":2014}` + u32_be(JSON长度) + `cameralbum` + `21 00 00 00 2F` + ID + `FF FF FF FF` + 11 字节固定魔数(`1B 2A 39 48 57 66 75 84 93 A2 B3`,三份样本逐字节一致);
   - MP4 = H.264 **Baseline** 1080p24、整 3.000s、faststart(Lavf61,同为 ffmpeg 转码),文件末尾追加**同一份凭据**,包在顶层 `uuid` 盒(usertype `vivoMediaExtInfo`,盒长 0xA8 = 8+16+144)内;
   - 配对 = 同名 + 双端同 ID;ID 取 Mimo 形态:13 位 unix 毫秒 + 15 个 0(28 字符)。
3. **PRD §9.2「安卓动态照片 = 单文件 jpg」的前提对 vivo S15 不成立**;v1/v2 失败根因即此(识别层不走 GCamera 路径),offset 补齐(D12)只是顺带修复。

**裁定**:vivo 认证目标的交付格式改为「Mimo 兼容配对」(`tolive-mp::vivo` 模块):H.264 Baseline 转码 + 同名配对 + 双端凭据。GCamera 单文件合成器保留(小米/三星目标待真机验证,T2/T3)。PRD §9.2 / §14.3 随 v0.4 重写:vivo 达标口径 = 「同名配对在相册可长按播放」。

**round3 结果(2026-11-07)**:v3 验证包(9 组 Mimo 兼容配对)在 vivo S15 相册**播放成功**(用户确认)。vivo 达标路径打通。§14.3 的 30/30 全量验收与机型矩阵留待正式验证阶段;实测产物为 H.264 **Constrained** Baseline(libx264 `-profile:v baseline` 所致),兼容面比 Mimo 的 Baseline 更保守,通过。

## D14 · M2.5 落地口径:SQLite 库 / 增量扫描 / 代理缩略条(2026-11-07)

- **库**:`~/.tolive/library.db`(rusqlite bundled,WAL),schema 对齐 §10.1 并新增 `lrf_path` 列;`codec/width/fps/has_gps/device_model` 列已建,值随 M2.6 的 mp4 box 解析回填(djmd 免依赖读设备/GPS)。
- **增量扫描**:按 path + size + mtime 判变;命中且 duration>0 即复用(不再 ffprobe);sha256 后台校验与递归子目录留待后续。
- **缩略胶片条**:N = clamp(⌈T/8⌉, 4, 16)(§5.1);帧源优先级本期实现 **LRF > 正片**(MJPEG 轨优先留 M2.6,需逐文件探测流索引);fps 滤镜单次 ffmpeg 管道抽全帧(mjpeg pipe → SOI/EOI 切分),fps 边界偶发少 1 帧,UI 按实际帧数渲染;缓存键 fnv1a(path|size|mtime) → `~/.tolive/thumbs/<key>/NNN.jpg`(sha256 留待 §10.1 完整实现)。
- **UI 资产**:缩略经 Tauri assetProtocol(`$HOME/.tolive/**`)渲染,不走 base64;为此 src-tauri 启用 `protocol-asset` feature。
- **导出记录**:导出随写 cliplet 表(export_state=1),「导出记录」页展示最近 50 条(时间/源/中心/窗宽)。
- **环境备忘**:Windows 下中途 kill 编译进程会损坏 cargo 增量缓存,表现为 rustc `STATUS_STACK_BUFFER_OVERRUN`;以 `CARGO_INCREMENTAL=0` 重编可恢复。Rust 侧源码变更后必须 `cargo clean -p tolive-app --release` 再编,前端 dist 变化不会触发壳重编。

## D15 · 设置页与参数持久化(2026-11-07,M2.5.1)

- 导出参数迁出快速模式页,进侧栏「设置」;**唯一真值 `~/.tolive/settings.json`**(serde camelCase;文件缺失/损坏 → 出厂默认 W3.0 / Δ0.6 / 固定 3 张 / 封顶 8),规则预览与导出命令均读盘取参,保存即生效(PRD §14.1:重启保留,恢复默认才回厂;非法输入收敛到合法区间)。
- 快速模式页只剩:源目录 + 扫描 / 素材库网格 / 导出目录 + 规则预览 + 开始导出;当前参数以摘要行展示并指路「设置」。
- **环境备忘(续 D14)**:rustc release 编译出现**跨 crate 随机崩溃**(0xc0000409 / 0xc0000005,内存 78GB 空闲排除压力;dev-profile 始终正常;同代码重试可通过)→ 遇崩先 `-j 2` 限并行重试;workspace 固化 `[profile.release] opt-level = 2`(顺带降 LLVM 优化激进度)。

### D15 round2(同日):目录入设置、跨模式共用,快速模式两步走

- **目录上移**:源目录/导出目录进「设置」并持久化(settings.json 新增 srcDir/exportDir);**源目录跨模式共用**——快速模式与人工精选读同一份,选一次两边生效,无需重复操作。
- **快速模式 = 选目录 → 一键导出**:export_quick 自带增量扫描(不走素材库缩略条,不依赖先点扫描),`QuickRequest` 与内存扫描态整个移除,命令零参数;素材库网格改为后台自动整理(启动/换目录触发),导出不等待它。
- 交互细节:快速页源目录行的「选择…」与设置页写入同一份设置;导出目录未配置时导出按钮禁用并提示。

## D16 · M3 人工精选落地口径(2026-11-08)

- **持久化**:tolive.json sidecar(§10.2 字段原样 snake_case),位置 `<源目录>/.tolive/<文件名>.json`;旗标变更防抖 250ms 自动保存,退出时间轴强制落盘;重进原位恢复。source_sha256 留空(M2.6 回填)。
- **预览源**:优先 **LRF**(H.264,WebView2 必定可解,且与正片帧级对齐),无 LRF 用正片(HEVC 依赖系统解码器);正片仅用于封面抽取与切段,预览不解 HEVC。
- **时间轴**:胶片条铺轨 + 旗标窗叠加 + 播放头;点击轨道 = 落旗并 seek;拖旗挪位;滚轮缩放(8~600 px/s);旗窗贴边收缩(center 夹到 [W/2, T−W/2],T<W 时整条收缩为窗)。
- **快捷键**(§12 子集):Space / J·K·L(按 ffprobe 帧率步进)/ M 落旗 / Shift+M 标废 / Delete 删旗 / Shift+←→ ±0.1s(Alt ±0.5s)/ Ctrl+Z·Y 撤销重做(每媒体 100 步)/ Esc 返回。**F 寻最清晰帧暂缺**——需要帧像素分析,随 M4 探针(跳黑/寻清晰)一并实现。
- **批量导出**:导出 = 逐旗调 export_cliplet(vivo 配对,mode=1 精选落库),标废自动跳过;库卡片 ⚑N 徽标 + 顶部「⚑N · 跨 M 视频 · 批量导出」;PRD 的画廊预审(Screen C)随 M4 落地,当前以日志流水替代。
- 撤销/重做作用于旗标数组快照;Esc 关闭时间轴即落盘返回素材库。

## D17 · 扫描线程模型重做:UI 冻结修复(2026-11-08)

**现象**:选择源目录后 UI 整体冻结。根因两层:`scan_dir`/`probe_media` 是同步命令,跑在 Tauri **主线程**上(webview IPC 全被堵死);M2.5 重构时并行 ffprobe 退化成了串行,缩略条也是逐文件串行 ffmpeg。

**修复**:
1. `scan_dir` / `probe_media` 改 **async + spawn_blocking**,重活全部离开主线程;进度事件因此可以实时到达 UI(此前事件被冻在队列里)。
2. `scan_records` 恢复 **8 线程并行 ffprobe**(仅元数据;增量命中的文件零开销)。
3. 缩略条 **4 路 ffmpeg 并发**(jobs 与卡片槽位按 chunk 分治,worker 直写自己的槽位);进度用 AtomicUsize 计数,跨线程 emit;缩略失败不中断扫描,以 `scan-warning` 事件推给日志页。
4. 前端监听 `scan-warning`;首次扫描 113 个文件的预期耗时从"分钟级 + 全程冻结"降为"分钟级 + 全程可交互"。

**经验**:Tauri 同步命令 = 主线程执行;任何超过几十毫秒的命令都必须 async + spawn_blocking。

## D18 · 扫描提速与终端弹窗清除(2026-11-08)

- **终端弹窗**:GUI 程序派生 ffmpeg/ffprobe 子进程时 Windows 默认开新控制台——8 路探测 + 4 路缩略 × 上百文件即几百个黑窗。ffmpeg 封装统一挂 `CREATE_NO_WINDOW`(0x08000000)创建标志。
- **快速模式不再等待预览**:`scan_dir` 卸掉缩略条生成,纯增量扫描(8 线程 ffprobe 仅对新文件)——秒级返回,卡片缩略条为空时不影响导出。
- **缩略条后台化**:新增 `generate_thumbs` 命令(扫描完成后前端异步触发),4 路 ffmpeg 并发逐文件生成,每完成一个发 `thumb-ready` 事件,前端逐卡填充胶片条;全部走完发完成日志。缩略生成与导出互不阻塞。
- worker 线程不触碰 SQLite(rusqlite Connection 非 Sync):缩略结果经 Mutex 收集,由协调线程统一落库并发事件。

## D19 · M4 落地:画廊预审(Screen C)+ 像素探针补全(2026-11-08)

- **画廊(Screen C,§9.6 v1)**:精选批量导出的强制预审——「导出本片旗标」「批量导出旗标」一律先进画廊:封面缩略(取旗标中心最近的胶片帧)、勾选/全选反选/移除所选、右下「确认导出 N 张」;确认后才落盘,清空的条目不回写。跨视频批量与单片共用同一队列。体积估算(§9.6「预计 ≈47MB」)随媒体码率入库后补(M2.6)。
- **像素探针补全(§6.4 两个轻智能从 no-op 变真)**:
  - `FfSharpnessProbe`:按时刻抽 160×90 灰度帧,4-邻域拉普拉斯方差(0-255 尺度);
  - `FfLumaProbe`:抽 [t, t+span] 的 4fps 灰度帧序列取平均亮度,读不到帧按正常亮度处理(不误触发跳黑);
  - core 抽出 `sample_peak` 公共采样,`find_sharpest_peak` 供精选 F 键(±1.5s),快速导出在规划阶段按设置挂探针(每媒体构建一次,跨旗标复用)。
- **设置**:新增「跳黑帧 / 寻最清晰帧」开关(出厂默认开,PRD §6.4);关闭时快速导出零探针开销。
- **遗留**:画廊封面为胶片帧近似(导出时才抽真封面);体积估算待码率入库;苹果档(HEIC+iPhone 实机)为 M5 专项。
- tolive-mp 正式依赖 tolive-core(探针 trait 实现);svelte-check 纳入验证链(0 error)。

## D20 · UI 语言切换 OpenCut 风格(2026-11-08)

用户以 OpenCut(开源视频编辑器)为参照优化界面;研究其桌面端源码(GPUI:`apps/desktop` shell/theme/button)与 web 端 token(shadcn neutral 暗色)后整体重构 `app/`。

- **设计 token 化**(app.css):全量替换硬编码 rgba——`--bg #0a0a0a` / `--card #171717`(侧栏、面板、动作条)/ `--primary #e5e5e5` / `--secondary #262626`(徽章/交互色)/ `--muted-fg #a3a3a3` / 边框白 10% / 圆角 10px(sm 6 / md 8),与 OpenCut `theme.rs`/`styles.css` 暗色值一一对应(仍是纯灰,守黑灰白约束)。
- **按钮系统**:`.btn` 变体(primary/outline/ghost)+ 尺寸(sm 24 / md 28 / lg 32 / icon),hover 降透明度(0.8/0.7),disabled 0.5——对齐 OpenCut `button.rs`。全站按钮统一收编。
- **布局**:侧栏 184px(图标+文字项,active=accent 底,去 inset 高亮条);每页「工具条页头(44px,小标题+右对齐动作)+ 内容区」扁平面板结构;底部动作条归入快速/画廊页自身。emoji 导航图标 → 内联 lucide 描边 SVG(脚本内 ICONS 表,{@html} 渲染);旗标 🚩 → flag 图标。
- **精选编辑器改三段式**(OpenCut shell 结构):页头(返回/撤销重做/寻清晰/导出)→ 主区(视频自适应居中 + 右侧 280px 旗标检查器面板)→ 底部时间线区(走带条:播放/暂停、时间码、快捷键提示、缩放百分比;胶片轨道)。旗标行新增「寻清晰」单行按钮。
- **交互补全**:素材卡片右键菜单(进入精选/打开所在文件夹,Esc 捕获阶段拦截避免连带退出精选);空状态统一居中图标卡(替代散排文字);快速页无源目录时直接给「选择源目录」按钮。
- **实现细节**:两张重复的素材卡片模板收敛为 Svelte 5 snippet `mediaCard`;模板+样式整段重写(脚本逻辑零改动,仅加 ctx 菜单与图标表);svelte-check 0 error(16 条 a11y 警告,与重构前同源),浏览器冒烟验证(快速/设置/精选空状态)通过。
- release 构建遇 LNK1104:旧实例未退占住 exe——taskkill 后重链即过(与 D15 rustc 崩溃无关)。

## D21 · 精选页导航性重做:时间轴可用性(2026-11-08)

用户报告时间轴"预览只能显示前面的部分"。诊断:抽帧本身覆盖全片(首尾帧内容验证不同),根因是**导航能力缺失**——`filmstrip_count` 封顶 16 张(45 分钟片每张代表 169s,拉伸成 6770px 宽糊墙),默认 40px/s 下轨道 10.8 万 px,而滚轮被缩放独占、滚动条仅 8px、无拖拽平移、播放头不跟随。

- **时间轴交互重排**:滚轮 = 水平平移;Ctrl/⌘+滚轮 = 以光标为锚缩放(缩放前后光标指向同一时刻);播放头越出视口自动居中跟随(seek 与播放 rAF 均生效)。初始缩放从 min 40px/s 放宽到 8px/s(长片总览优先)。
- **高密度时间轴条** `gen_tl_strip`:间隔 ≥2s、总数 ≤240 帧,缓存 `thumbs/<key>/tl/`(键与库缩略同源);`extract_filmstrip` 增 `skipkey` 参数(-skip_frame nokey 只解码关键帧,长片快一个数量级,时刻误差 ≤GOP≈1s);未就绪时先用库 16 张垫底。渲染端按密度抽稀(`span*px/140` 取整跳帧),缩小不糊、放大仍在。
- **刻度尺**:轨道上方 22px 标尺,步长自适应(0.5s-1200s,≥72px/格,DOM ≤400 根),点标尺 = 仅 seek 不落旗。
- **上一条/下一条**:页头 skip-back/fwd 按钮 + `n / N` 位置徽章;切换前先落盘当前旗标再 probe+load,无缝换片;快捷键 PageUp/PageDown。
- **卡片即点即进**:素材卡整卡 click/Enter = openPicker(role=button + tabindex),移除冗余「精选」小按钮;右键菜单保留。
- **顺手小项**:播放速度 0.5/1/2× 循环按钮(tbar);未选中旗标时 ←/→ = 逐帧 seek(选中时仍为微调旗标)。
- 验证:40 tests / clippy 0 / svelte-check 0 error / vite build。**遗留**:缩放超过 240 帧密度后仍会拉伸(zoom-自适应重抽为后续选项);旗标行封面微缩图、重叠窗警示待用户挑选(D21 讨论)。

## D22 · 时间轴手势对齐 Concat(2026-11-08)

以 Concat(GPUI 视频编辑器)时间轴实现(`panes/timeline.rs` + `ui/timeline/lanes.slint`)为参照,二次打磨精选页进度条:

- **缩放与手势成正比**:Ctrl/⌘+滚轮因数 = `pow(1.0025, -ΔY)`(每事件限 0.5~2×)——触控板连续小增量不再被固定倍率"一步跳三档";缩放范围放宽到 0.25~1200 px/s,打开精选初始缩放改为 `900/时长`(45 分钟片 ≈0.33px/s 一屏总览)。
- **ZoomToFit / Zoom±**:走带条右侧新增 适配全片(时长×1.05 摊到视口宽)/ − / + 按钮;键盘/按钮缩放的锚点规则照搬 Concat——播放头在视口内锚播放头,否则锚视口中心。
- **刻度尺 = 擦洗条**:按下即 seek、拖动跟随(mousemove→seekTo);悬停显示虚线预览轴 + 时间气泡(Concat 的 hover axis),拖擦洗时隐藏以免与播放头叠影。
- **刻度按可视窗渲染**(Concat first-tick 法):`scroll`/`resize` 同步 `{left,w}` 进状态,刻度从 `floor(scroll/step)` 起只画视口 ±1 屏(≤15 根),彻底摆脱"从 0 铺到片尾"的节点数与缩放梯上限;步长梯细化到 0.1s(90px 最小间距)。
- 修复:track 与 tl-wrap 双重 onwheel 导致滚轮事件处理两次(平移两倍速)。
- 验证:svelte-check 0 error / vite build;release 需 `cargo clean -p tolive-app --release` 再链(dist 变更不触发 shell 重建,重蹈 D16)。

## D23 · A 组细节采用 Concat(2026-11-08)

用户从 Concat 布局/交互评估清单中挑了 A 组 7 项:

1. **拖时间码擦洗**:走带条时间码横向拖动 = 走带(240px/s),Concat 监视器 NumberField 手势。
2. **快捷键单表**:`SC[]` 表驱动 `handleKey` 分发 + `scTitle()` 生成按钮 title + 提示条,三处同源永不漂移(Concat keymap.rs 模式);顺手补 **E = 导出本片旗标**,字母键全部排除 Ctrl/⌘/Alt(修掉 Ctrl+F 被劫持的旧行为)。
3. **键帽原语**:提示条由纯文本改为 Kbd 键帽芯片 + 动作名(Concat kbd.slint 式底唇小键)。
4. **Toast**:右下角瞬时通知(成功 3.2s / 警告错误 5.2s,点击关闭,最多同屏 4 条),素材就绪/导出完成/设置保存/恢复默认/画廊导出五处接线;日志仍全量记录。
5. **分段控件**:播放速度 0.5/1/2× 由循环按钮改三段可见选择;设置页「张数策略」复选框改两段(固定 3 张/按长度递增)。
6. **素材库搜索**:文件名即时过滤(快速页与精选列表共用 libQ),计数徽章显示 n/N,无匹配给提示。
7. **键盘焦点环**:全局 `:focus-visible` 白色 outline(输入框除外,以边框反馈)。

验证:svelte-check 0 error / vite build;release 按 D16 规程 clean 后重链。

## D24 · 预览舞台化 + 布局可调(Concat monitor/splitter 移植,2026-11-08)

按用户确认的推荐方案(探讨稿 A1~A6)重构精选页预览框与时间轴:

- **预览舞台化**(Concat stage 模型):视频默认 fit 居中;Ctrl/⌘+滚轮以指针为锚缩放(0.25×~4×,pow 1.0025 正比);黑区拖拽平移;离开 fit 态后右上角浮出「Fit」,双击黑区也可复位;换片自动回 fit。
- **transport 归位**:预览框下方新增 40px 走带条——左时间码(拖擦洗)、中 上一帧/播放/下一帧、右 速度分段;时间轴走带条只留键帽提示 + 缩放组,变纯工具条。
- **双分隔条**(Concat splitter:悬停显 2px 线、全长度、命中区外扩):预览│旗标列表(220~420px)与 主区│时间轴(150~380px)可拖,localStorage `tolive.picker.layout` 持久化,时间轴默认 180px。
- **播放头 Concat 化**:2px 线改 1px + 顶部 11×9 倒三角手柄(z 置顶,可拖拽 seek)。
- **轨道高度自适应**:track = tlH − 60(88~320px),胶片条 cover 填充,不再写死 88。
- **测试装置**:`app/src/mock.ts` + `?mock` 入口注入假 `__TAURI_INTERNALS__`(含 convertFileSrc——v2 会委托它,漏了会在渲染期炸),无素材即可全交互验证时间轴/transport/分隔条/播放头/换片;构建目标 es2021 不支持顶层 await,main.ts 改 then 链保证 mock 先于挂载。
- 验证:mock 页实测 拖分隔条(持久化 ✓)、Ctrl+滚轮出 Fit ✓、播放头拖拽 seek ✓、轨道落旗 ✓、上下条换片 ✓、45min 片 0.3px/s 一屏总览 ✓;svelte-check 0 error / vite build / release clean 重链。

## D25 · 窗口尺寸记忆(2026-11-08)

用户要求以自己调好的窗口尺寸作为启动默认。采用官方 `tauri-plugin-window-state`:

- **只记尺寸与最大化**(`StateFlags::SIZE | MAXIMIZED`),不记位置——防止换显示器/断投影后窗口恢复到屏外;状态文件 `%APPDATA%\com.tolive.app\.window-state.json`,关窗时写入、启动时恢复。
- **消闪**:tauri.conf 窗口加 `"visible": false`,setup 里 `show()`——先按配置创建(隐藏)→ 插件恢复尺寸 → 再显示,首帧即目标尺寸。
- 验证:WM_CLOSE 优雅退出写盘 → 重启 GetWindowRect 前后一致(1056×859 外框 = 1040×820 逻辑 + 边框/标题栏);taskkill /F 不走保存流程,验证必须优雅关闭。
- 用户此后只需:调整窗口 → 正常关闭 → 之后每次启动即该尺寸(最大化状态同样记忆)。

## D26 · 快速导出提速三件套:缩略让路 + 分相进度 + 探针批量化(2026-11-08)

用户目标:快速模式"尽可能快地导出"。诊断结论:缩略条并无锁,真正的耗时源是
规划阶段每采样一个 ffmpeg 进程(跳黑最坏 0.45T÷0.1 个、寻清晰 7×锚点个)的冷启动风暴,
且规划期间进度条 `0/0 · 0%` 完全沉默,体感像"被缩略条卡住"。三项修复:

- **A 缩略让路**:`EXPORT_BUSY: AtomicBool`,`generate_thumbs` 4 路 worker 每文件前检查,
  忙则收工;前端 `doExport` 结束后重新 `generate_thumbs` 续跑(缓存天然断点续传)。
- **B 分相进度**:`Progress` 加 `phase`("analyze"/"export"/"thumbs")。张数只依赖时长与模式 →
  抽出 `quick_pick::cliplet_count` 与 `pick()` 同一实现(§14.1 口径由单测
  `cliplet_count_matches_pick` 锁死),规划前即可得精确 total;分析相 UI 显示
  "分析中 i/N · 文件名",按钮文案同步。
- **C 探针批量化**:trait 加批量方法(默认实现退化为逐个调用,mock 测试不受影响):
  - `SharpnessProbe::laplacian_variances`:±radius 整段一次抽帧流(SUBTICKS=8 倍加密网格),
    内存里按时刻对齐取帧;网格帧缺失(EOF)回退单帧精确采样;
  - `LumaProbe::mean_lumas`:覆盖全批的 4fps 缩小灰度流一次抽完,窗口均值内存里算;
    `find_first_normal` 按 30 步/批分块,批间保留"找到即停"早退;
  - 每 Cliplet 的抽封面+切窗两进程并发(`thread::scope`)。
- **真机校验**(DJI 4K120 素材,7 点 ±0.5s + 30 点 0.1s 步进):批量与逐帧数值完全对齐
  (清晰度 Δ=0;亮度 Δ≤0.035,判黑阈值 0.08 远未触碰),亮度 6.7×、清晰度 2.2× 提速;
  首版网格不加密时清晰度采样落在不同源帧(Δ 至 80)且末帧缺失,即为此加 SUBTICKS 与回退。
- 验证:cargo test 40 通过 / clippy 0 / svelte-check 0 error / vite build / release clean 重链。

## D27 · 快速模式素材加载重构:胶片条退役,单帧封面(Concat media-bin 式,2026-11-08)

用户目标"尽可能快",采纳 Concat 的素材加载模型(ref/concat 研究:studio/bin.rs 的
poster 优先机制、host.rs media_poster、media-pane.slint 卡片式样):

- **单帧封面**:`tolive_mp::extract_poster` 一次 seek 抽 1 帧、scale=480:-2 q3,
  直落 `thumbs/<key>/poster.jpg`(缓存键同 fnv1a(path|size|mtime))。取帧时刻
  **min(0.25T, 2s)**(Concat poster_instant):跳过片头黑场又足够靠前——DJI 素材
  部分开头曝光未稳,t=0 不代表性,经用户确认。
- **gen_posters 替代 generate_thumbs**:4 路并发、逐文件发 poster-ready;
  删 ThumbJob/ThumbReady/filmstrip_count/胶片条管线,extract_filmstrip 仅存
  gen_tl_strip(skipkey 快路径)使用。EXPORT_BUSY 让路、导出后续跑照 D26。
- **卡片重构**(media-pane.slint 式样):16:9 图区 object-fit cover(小卡 contain
  黑边浪费一半);未就绪 = secondary 底 + 大号淡 play 图标("不是黑窟窿");时长角标
  移进图内右下角垫 scrim,格式 m:ss(Concat Fmt.short-duration,2707.9s→45:08);
  文件名 + ⚑/LRF 徽章一行在下。
- **下游适配**:画廊旗标预览图改用封面(时刻不精确但零成本,跨视频导出经 cards
  映射补齐);精选页 tlFrames 只走 tlThumbs(thumbs 后备删除);MediaCard/PickerState
  的 thumbs 字段退役。
- **实测**:真机库 115 个视频 15s 内封面全部生成(~8 个/s,4 路);单张 480×270
  JPEG ≈ 22KB,二次启动零解码全命中;mock 页实测占位态/角标/精选页无回归。
- 卡片密度(用户验收反馈:太大):网格 minmax(300px)→**150px**、gap 12→8px,对齐 Concat 素材箱
  (min-card 88px + gap 8px);meta 5px 8px / 文件名 11px / 卡内徽章 10px / 角标 10px / 占位图标 22px。
- 验证:cargo test 41 / clippy 0 / svelte-check 0 error / vite build / release clean 重链。

## D28 · 导入体验三件套:拖拽导入 + 渐进上屏 + 递归扫描(2026-11-08)

用户"参考 Concat 优化导入素材方式",探讨后拍板 A+B+C(语义取推荐默认:拖入文件夹=
切库、拖入散装文件=共同父目录、递归默认开+可关):

- **拖拽导入**(Concat platform.rs DropHandler 同款):前端
  `getCurrentWebviewWindow().onDragDropEvent` 计数 enter/leave 维持遮罩;
  drop → 新命令 `resolve_drop`:任一为目录取第一个,全为文件算最近共同父目录
  (`common_parent`,盘符大小写不敏感、组件边界防 `d:\v` 吞 `d:\v2` 误判,4 个单测),
  再 save_settings 联动既有"srcDir 变化→自动扫描"效应。遮罩 pointer-events:none,
  落点事件直达窗口;视觉 = folder-open 图标 + "松开以导入素材"。
- **渐进上屏**(Concat 流式哲学):scan_dir 拆 scan_plan(增量复用+待探测)+ probe_new
  (8 线程 ffprobe,mpsc 逐份回传);复用记录即时发 `scan-card`,新文件探测一份发一份,
  前端边扫边长(scanSeen 去重 + 按 path 排序,scanning 关闭后的迟到事件忽略);命令返回值
  仍为完整排序列表作权威收口。run_export/gen_posters 换 scan_plan+probe_new 静默回调。
- **递归扫描**(DJI 整卡拷贝常见 DJI/100MEDIA):list_mp4s 深度 ≤3 递归、跳过隐藏与
  符号链接目录、无权限子目录静默跳过;设置 `recursive_scan`(serde default 出厂开)
  + 设置页"包含子目录"开关,scan_plan/all_flags 共用。
- 验证:cargo test 45(新增 common_parent 4)/ clippy 0 / svelte-check 0 error /
  vite build / mock 页网格与设置页新开关截图无回归 / release clean 重链。

## D29 · FFmpegLocator:工具链定位、启动体检与热切换(2026-11-09)

M2.0 欠账兑现。参考 Concat:其解码管线走 gstreamer FFI,ffmpeg CLI 仅边角场景纯 PATH
查找+缺了静默跳过;可取的是"早检查、早报告、缺了给明确指引"。我们的 ffmpeg 是全链路
刚需,策略取反向:缺了要第一时间响亮失败。

- **四级定位**(`tolive_mp::ffmpeg::resolve_from`,纯函数可测):设置页指定目录 →
  `TOLIVE_FFMPEG_DIR` 环境变量 → PATH 逐目录 → 程序目录(含 `ffmpeg/` 子目录,发行版内置位);
  **ffmpeg+ffprobe 同目录成对命中优先**(两侧版本混搭是隐患),否则两侧独立回退,
  全落空退回裸名(与旧行为一致)。进程内 `Mutex<Option<Arc<ToolPaths>>>` 缓存一次。
- **热切换**:save_settings 检测 ffmpeg_dir 变化(含恢复默认)即 `relocate()` 清缓存,
  下一次 spawn 前重解析,无需重启;`command()` 单点收口(全仓唯一 ffmpeg/ffprobe 派生处)。
- **启动体检**:`check_tools` 命令跑 `ffmpeg -version` 解析版本段,前端启动即记日志
  "工具链就绪:ffmpeg 7.0.2 · PATH · 路径";失败则 err 日志 + 通知指引设置页。
  run_ffmpeg 启动失败的信息带上解析路径与来源。
- **设置页**:目录面板新增 FFmpeg 行(选择…/清除,空 = 自动定位)。
- 本机验证:ffmpeg 7.0.2 在 `H:\soft\ffmpeg-7.0.2-essentials_build\bin`(PATH 命中)。
- 验证:cargo test 48(新增 resolve_from 成对/独立回退/裸名兜底 3 个)/ clippy 0 /
  svelte-check 0 error / vite build / mock 设置页截图 / release clean 重链。
- 发行版随包(用户拍板"可以放在同目录"):ffmpeg/ffprobe 7.0.2-essentials 已复制到
  `target/release/`(与 tolive-app.exe 同目录)。本机 PATH 命中优先照旧;无 PATH 的
  干净机器自动落到程序目录副本,绿色包开箱即用。注意:全量 `cargo clean` 会连同
  副本一起删,`clean -p tolive-app` 不受影响。

## D30 · v1.0.0 Windows 安装包(NSIS)(2026-11-11)

用户拍板打包 v1.0.0。tauri build(bundler 首次启用):

- **配置**:`bundle.active=true`、`targets:["nsis"]`、`resources:["ffmpeg/ffmpeg.exe",
  "ffmpeg/ffprobe.exe"]`(源 = src-tauri/ffmpeg/,装到 `<安装目录>\ffmpeg\`——正是
  D29 定位器的"程序目录"候选,绿色机器开箱即用);工作区版本 0.1.0→1.0.0(全 crate
  同步),侧栏 ver 字面量同步;NSIS 语言 SimpChinese+English。
- **CLI 调用姿势**:tauri CLI 必须从含 tauri.conf.json 的目录(或其父)调用,否则
  panic;beforeBuildCommand 的 cwd = **项目根**(CLI 从 src-tauri 调用时归一化为
  app 目录),故命令写为 `cd app && node node_modules/vite/bin/vite.js build`
  (根相对;pnpm 在子 cmd 里时有时无,node 直调 vite 更稳)。
- **产物**:`target/release/bundle/nsis/ToLive_1.0.0_x64-setup.exe`,46.11 MiB
  (两个 86MB 的 ffmpeg exe 压缩后可接受),未签名——他人机器首次运行会有
  SmartScreen 提示(更多信息→仍要运行)。
- **端到端验证**:PowerShell 静默装到临时目录(Git Bash 直调 /S 会被 MSYS 路径转换
  吃掉,/D 失效;`MSYS_NO_PATHCONV=1` + PowerShell & 调用可靠)→ 布局 = 主程序 +
  ffmpeg/{ffmpeg,ffprobe}.exe + uninstall.exe → 装出的 ffmpeg 可运行 → /S 卸载干净。

## D31 · Android v1(Dart/Flutter):vivo S15 快速导出,一步到位(2026-11-16)

用户拍板:Dart 重构安卓版、相机直连与本地管线**并为一步**、风格对齐桌面端。环境取
Holter(Flutter 3.47.9 @ H:\flutter,SDK @ H:\Android\Sdk,模拟器 Holter_Pixel),
相机连接取 osmosis(免 DJI SDK,BLE+WiFi+DUML,硬件验证协议)。

- **工程** `mobile/`(com.tolive.app,minSdk 29):暗色 token 与桌面端 app.css 同源
  (#0A0A0A/#141414/#262626/#FAFAFA/#A3A3A3/白 10% 描边);三页 = 素材库(快速模式)/
  相机直连/导出记录,底部导航;卡片 16:9 海报 + 时长角标(scrim)+ 文件名,密度对齐
  桌面版(maxCrossAxisExtent 190)。
- **算法移植**(lib/core):quick_pick.rs → Dart 逐字对齐,Rust tests/quick_pick.rs
  17 个用例 1:1 对拍全绿;XorShift64 用 `>>>` 与 VM 包装乘法保逐位一致;fnv1a_hex
  与 db.rs 同源(Rust 向量断言);亮度 64×36 均值 + 160×90 四邻域拉普拉斯方差与
  tolive-mp 同口径;MP4 mvhd 盒解析替代 ffprobe(仅元数据)。
- **Kotlin 插件**(MainActivity 桥 tolive/media):MediaStore 枚举(DCIM)、
  MediaMetadataRetriever 灰度帧(探针/封面共用)、单帧 JPEG 封面(D27 口径
  min(0.25T,2s),480px,fnv1a(path|size|mtime) 缓存)、**关键帧对齐流复制切窗**
  (MediaExtractor+MediaMuxer,零转码,旋转元数据透传)、D13 同名配对
  (IS_PENDING 流程写 DCIM/ToLive)。
- **相机直连**:osmosis 核心六包(ble/camera/core/dcf/duml/net,39 文件)原包名嵌入,
  DjiCameraCore 门面 + tolive/camera 通道;BLE 扫描真接通(OsmoScanner fff0+model byte);
  **配对编排骨架待真机联调**(GattClient→07/45/46→WiFi 凭证→ApJoiner→CameraSession,
  参照 osmosis ui/MainActivity L1053-1390)。相机型号未确认:Action 5 Pro/6、Pocket 3/4、
  Nano 为硬件验证档,Action 3/4 需真机调协议。
- **模拟器 e2e 全链路**:推送 3 个合成 DJI 命名素材 → 扫描 3 卡 + 海报补齐 → 选 2 张
  → 探针/pick(中心 2.04s、窗 0.54~3.54)→ 流复制切窗 → 同名 JPEG+MP4 落
  DCIM/ToLive(拉回本地 ffprobe 验证:H.264 1080p、105 帧 ≈3.47s,起点贴关键帧符合
  流复制语义)→ 记录页可见。2s 黑片被 SkippedTooShort 正确跳过。
- **真机踩坑**:①Android 13+ 无 READ_MEDIA_VIDEO 时 MediaStore 只回自己写入的行
  (0 rows 之谜);②permission_handler 最新版要求 compileSdk 37 → 锁 11.3.1;
  ③Dart 无 0b 字面量、num.clamp 返回 num、invokeMethod 泛型返回 T? 需解包;
  ④IndexedStack 常驻子树不刷新 → RecordsPage 按可见性重载。
- **产物**:app-release.apk 45.3MB(含 osmosis 核心);debug 175MB。
- 验证:flutter test 32 全绿(含对拍)/ dart analyze 0 error / 模拟器 e2e 截图
  (网格/权限/记录/相机四态)/ 真机待办:S15 实况识别验收 + 配对编排联调 + 性能实测。

## D32 · 真机反馈两修:千级素材滚动卡顿 + 蓝牙权限弹窗(2026-11-16)

S15 真机实测反馈:①素材库(约 1000 条)滑动卡顿;②扫描相机抛 PlatformException
(need 蓝牙权限),未主动弹窗申请。

- **卡顿三因三修**:
  ①媒体桥方法原本在**主线程**执行 —— `getFrameAtTime`/`MediaMuxer` 是百毫秒级
  阻塞调用,千级素材补封面期间主线程持续被卡。改为主线程只收发消息,媒体操作全部
  落 `Executors.newFixedThreadPool(2)` 后台线程,Result 经 runOnUiThread 回主线程。
  ②海报就绪逐张 setState → 千次整页重建。改为攒批:dirty 标志 + 500ms 定时 flush。
  ③海报全尺寸解码 → ImageCache 单张 ~518KB,默认 100MB 缓存只装 ~190 张,滚动
  反复重解码。Image.file 加 `cacheWidth: 400`(卡片显示宽 ≤190 逻辑像素),
  单张降到 ~325KB + `filterQuality: medium`。
- **蓝牙权限**:BLUETOOTH_SCAN/CONNECT 是 Android 12+ 运行时权限,扫描前主动
  request(bluetoothScan/bluetoothConnect/locationWhenInUse;location 兜 vivo ROM 的
  严格策略);拒绝时给出系统设置指引而非裸异常。
- **回归**:模拟器重跑导出全链路 OK(含选中已导出派生文件的场景),flutter test 32
  全绿,analyze 0 error;release APK 45.3MB 重新产出供真机复测。

## D33 · 配对状态机实装:相机屏确认可达(2026-11-16)

真机反馈:扫描已发现 OsmoAction4-E485(确认用户相机 = **Action 4**,osmosis 硬件验证
档),但点连接后相机屏不出现 OSMO 确认——根因:D33 的 connect() 是骨架,只做了 GATT
连接+武装配对,从未发出 SetPairingPIN,相机自然不弹确认。

本次把 osmosis ui/MainActivity 的 BLE 胶水完整移植进 DjiCameraCore:

- **配对序列**:onReady → sessionPing 0x00/0x2b[04 00](Mimo 对睡眠相机第一写)
  → +120ms SetPairingPIN(07/45,固定 identity = DjiPairMessagePayload.DEFAULT_
  IDENTIFIER;相机按 identity 记忆审批)→ 2.5s/5s 无回复重发(fff5 无响应写会丢帧)。
- **通知分发**(蓝牙线程 → 主线程):REQUEST(flags 0x40)自动回对偶响应
  (目标字节序对调/回显 id/00 payload;00/81 用 APP_DEVICE_INFO),否则 ~6s 被踢;
  0x07/45:01=已配对 → 直接走凭证,02=等待相机屏确认(状态回显 UI);
  0x07/46 以 REQUEST 形态到达 = 屏幕已批准 → ACK → onPaired。
- **onPaired(幂等)**:节流写 0x53/0x10(唤醒)→ 0x07/07 SSID → 0x07/0e 密码
  (+100/900/1400ms);+4.5s 兜底报"未取到凭证"。
- **数据链**:ApJoiner 加热点 → CameraSession @192.168.2.1(端口按型号 9004,握
  手不通自动 alternate 到 10004——Action 4 在验证档)→ fetchFileList → keepalive
  → 文件清单回 Dart。
- **下载**:MediaDownloader(Job=file)自带 MediaStore 落库 + 断点续传,逐文件或
  下载全部;下载完素材库刷新即见。
- **UI**:相机页实时状态行(state 事件经通道推送),连接成功切文件清单
  (文件名/体积/时长/分辨率 + 逐行下载按钮),下载完成打勾。
- 构建修复:Kotlin 属性引用(::log)不能当函数类型 → lambda;nullable 回调
  cb?.invoke。release 45.4MB 重出,flutter test 32 全绿。
- 真机验证点(S15):连接后状态行依次推进"唤醒会话 → 配对中 → 相机等待确认"
  → 相机屏出现 OSMO → 批准 → SSID/密码 → 加热点 → 清单;若 4.5s 未取到凭证会
  明确报错(不再静默)。

### D33 补充(真机第二轮反馈,同日)

真机(release 包)点扫描即崩出 `Integer cannot be cast to Long`:Dart int 过标准
编解码按数值大小落 Integer/Long,桥侧 `argument<Long>` 强转炸。修:以 `Number`
读再 toLong;同类风险点排查一遍(其余参数为 String/Int,安全)。顺带:扫描分支
catch SecurityException 转成"缺少蓝牙扫描权限"清晰文案,Dart 侧只显示异常消息
不甩整段栈。模拟器验证:授权后扫描完整跑完 → 干净的"未发现相机"空结果路径;
release 45.4MB 重出。

### D33 补充 2(真机第三轮:连接静默卡住,同日)

真机:点连接后停在"连接 Osmo Action 4…"无任何后续(GATT 回调链在某一环静默卡死,
无超时、且 GATT 层日志不给 UI 看)。修:①connect 整体 15s 超时,超时报"相机可能被
其他 App 占用/不在身边";②connectGatt 的 SecurityException 捕获转明确失败;
③connectGen 代际号防超时后旧回调串扰;④**GATT/协议层日志直接显示在相机页**
(最近 8 行,log 事件经通道推送)——下次截图即可看到卡在哪一环(如
"GATT: connected (status=..)" / "service fff0 NOT found. Present: ..." / MTU)。
release 45.4MB 重出。

### D33 补充 3(真机第四轮:GATT 无回调,同日)

日志框显示 connectGatt 后 15s 内回调一次都没来。对照 osmosis onCameraChosen/
connectAndOffload 发现两处偏差,均已修:

①**配对令牌错了**:osmosis 用 `currentModel.pairingToken`(相机 = "osmo",无人机 =
"DJI FLY";WiFi 凭证只对正确令牌释放),我此前发的是自编串 —— 即使 GATT 通了,
凭证一步也必死。
②**泄漏的 GATT 不清理**:osmosis 每次连接前必调 teardownOffload("泄漏的 GATT/
keepalive 会让下一次 connect 卡死在第一步");我的超时路径只报错不 close,用户多次
点连接后,相机唯一的服务槽被挂起连接占满 → 后续 connect 永远无回调。修:连接前/
超时/失败统一 `teardownGatt()`(close 不触发回调,无串扰),并加重试 —— 单次尝试
20s 看门狗,第一次无响应清理后自动重试一次,两次都无响应才报"连接超时(两次尝试)"。
release 45.4MB 重出,模拟器回归无崩溃。

### D33 补充 4(真机第五轮前:对照两个可用实现的连接差异,同日)

完整读 protocol-map(408 行)+ 查 osmosis issues(#31:Action 4 用原版 app 直接工作)
+ 对照第二个确认支持 Action 4 的开源实现(dimadesu/dji-remote)。定位到我们与被验证
路径的两处差异并修复:

①**连接对象**:osmosis 对**扫描结果的 BluetoothDevice 对象** connectGatt,且选择页
扫描不停、点行即连;我们用 MAC 重新 getRemoteDevice 且扫描已停。BLE 地址分
public/random 两种类型,getRemoteDevice 重建的设备在部分 ROM 上地址类型解析失败 →
控制器向错误类型地址发请求 → 相机听不到 → **永无回调**(正是真机现象)。修:缓存
扫描结果设备对象用于连接。
②**重试路径**:第一次 20s 无回调后,自动"重新扫描 → 拿新鲜设备对象 → 扫描运行中
连接"(完整复刻 osmosis 验证路径),两轮无响应才报失败。GATT 就绪后停扫描。
另:embedded GattClient 补 connectGatt null 返回诊断(栈直接拒绝时显式暴露);
facade 补蓝牙开关检查。release 45.4MB 重出。
真机最终判定方案:若仍失败,装官方 osmosis(GitHub releases)A/B —— 原版同样失败
= 环境(ROM/相机固件/蓝牙栈状态);原版成功 = 我们残留差异,凭双方日志定位。

### D34(无线暂停,转有线 MTP + 素材库 v2,2026-11-17)

无线链路在 vivo S15 上卡 GATT 的排查到此为止(BLE/配对/datalink 代码全部保留,入口隐藏),
主线转**有线**:相机 USB-C ↔ 手机 OTG,标准 `android.mtp` 公开 API —— 与"相机插电脑"
同一条通道,无配对/token/DUML/WiFi,无线链路的翻车环节全部不存在。关键 API 经本地
android-37 jar javap 核对:`importFile(handle, destPath)` 流式落盘(大文件不占内存)、
`getStorageIds/getStorageInfo`(内置/SD 卡,对应无线版 storage={0|1})、
`getCompressedSizeLong/getDateModified`(大文件安全、秒级时间戳)。

**UsbBridge.kt**(tolive/usb 通道,object + 单线程 executor 串行化全部 MTP 同步 IPC):
detect(vendorId 0x2CA3 或厂商名含 DJI)→ requestPermission(FiMi mutable PendingIntent
+ RECEIVER_EXPORTED 动态接收器 + latch 超时)→ open(MtpDevice.open,失败即关连接)→
listFiles(逐存储递归 DCIM 树,深 ≤5,只收 .mp4,mtime 降序)→ import(importFile 落缓存 →
MediaStore IS_PENDING 入库 DCIM/ToLive/原片/ → 回查 DATA 路径)→ importAll(逐个
importProgress 事件,单个失败不中断整批,失败名单随事件同步 Dart)。拔线走
ACTION_USB_DEVICE_DETACHED 接收器:关会话 + detached 事件,Dart 自动回未连接态。
坑两处:getStorageIds 在 android-37 桩里是可空 IntArray?;Environment.DIRECTORY_DCIM
不能作 const val 初始化器。

**素材库 v2**(先对齐后实现,docs/library-v2-and-wired-alignment.md 五点全按推荐):
- 分源页签(相机素材默认/内部素材):来源靠目录标签 —— RELATIVE_PATH 以 DCIM/TOLIVE
  开头 = 相机素材(有线导入的原片 + 导出的成品),其余 = 内部素材。无本地库、重扫不丢。
- 内部素材目录 chips 单选(全部 N + 各目录计数,数量降序),来自 listVideos 新增的
  RELATIVE_PATH(bucket 字段),Dart 内存聚合。
- 排序:最近优先(默认)/最早/最大/最长,右上弹层;成品与导入原片分目录落
  DCIM/ToLive/动图 与 /原片(vivo 相册为 ToLive 子相册),相机全程只读。
- 预览页(video_player 2.14.1,Android 端 ExoPlayer):点卡片 → 播放/拖动进度/文件信息 →
  预览页内「导出动图」—— 交互从"点卡片直接导出"改为"先看后导";长按多选保留批量导出。
- 相机页改有线流程:3s 轮询 detect → 自动弹 USB 权限(被拒后轮询不再反复弹,等手动重试)
  → MTP 会话 → 文件列表(名称/大小/日期)→ 单个导入/导入全部(进度在 FAB 上)。
  无线 BLE UI 移除,日志框保留排障。
- 模拟器注意:API 36 上对 MEDIA_SCANNER_SCAN_FILE 广播建的行可能是 IS_PENDING=1
  (应用不可见),且 content update 改 pending 会把行删掉 —— 测试素材铺库后要按行查
  pending,必要时重推文件触发 FUSE 扫描。

验证:analyze 0 错误;flutter test 41/41 全绿(新增 library_logic_test 分源/聚合/排序/
格式化;widget_test 改定步 pump 避开 3s 轮询 Timer);release APK 47.6MB;模拟器 e2e
截图验证:相机页签(连接卡+已导入 4)→ 内部页签(chips 全部 7/Camera 3/DJI 3/Movies 1)
→ Camera 筛选(共 3)→ 排序弹层/最大在前 → 预览页播放 0:04/0:08 可拖动 → 预览页导出
→ 成品落 DCIM/ToLive/动图 且相机素材页签出现(共 5,大小降序)→ 相机页有线骨架
(未检测到相机+重试)。真机待验:插线 → USB 权限 → 枚举 → 导入(10 秒插线即验,不占
无线那两次机会;前置:vivo OTG 开关 + 数据线 + 相机开机)。

### D35(真机首轮有线反馈:砍无线 + 相机素材直连显示 + MTP open 失败诊断,同日)

真机 vivio S15 首轮有线验证:**USB 检测与权限全通**(素材库连接卡显示"OsmoAction4 ·
有线已连接"),卡在 `MtpDevice.open()` 返回 false(重试 4 次均失败)。用户同时提出三点,
全部执行:

①**砍掉无线功能**:CameraBridge/DjiCameraCore/嵌入 osmosis 包(44 文件)/camera_channel.dart
全部删除,manifest 移除 BLUETOOTH_SCAN/CONNECT、FINE_LOCATION、WiFi 权限,只留
READ_MEDIA_VIDEO + INTERNET + usb.host 特性。无线可从 ref/osmosis-main + D33 笔记恢复。

②**相机素材直连显示**(用户:"不需要导入 直接显示相机内的素材即可"):素材库相机页签重构
为两区 —— 「相机内 N」(connected 时列出 UsbFile,卡片带"相机内"角标,轻点 → 后台
importFile 拉取入 DCIM/ToLive/原片 → 自动重扫 → 直接进预览页,拉取中卡片转圈;区头有
"导入全部") + 「手机上 M」(已入库的相机素材,海报卡)。来源识别升级为三条兜底:
DCIM/TOLIVE 目录 ∪ DCIM/DJI 目录 ∪ DJI_ 文件名前缀(真机上此前无线下载落在 DCIM/DJI
的文件被误判内部素材,已归位 —— 模拟器回归:相机页签手机上 8,内部 chips 全部 4)。
连接生命周期收敛为 **UsbController 单例**(state/logs 两个 ValueNotifier):轮询/权限/
MTP 会话全局只有一份,素材库页签与相机页不再各自 detect/open 抢会话;相机页瘦身为纯
诊断页(引导 + 状态卡 + 存储 + 日志框 + 重试)。

③**MTP open 失败诊断加强**(UsbBridge):
- 新增 `describe()`:设备描述符摘要(VID/PID/配置数/各接口 class/sub/proto/端点数),
  随 detect 返回并注入错误文案 —— 下次失败时错误信息自带相机枚举了什么接口;
- **MTP 接口预检**:枚举各配置找 MTP 签名接口(class 6 或 255 + subclass 1 + protocol 1
  + 端点 ≥2),找不到直接报"相机未提供 MTP 接口——看相机屏幕 USB 提示选『传输文件/MTP』,
  或重启相机后重插",不再盲目 open;
- 若第 0 配置无 MTP 接口,先 setConfiguration 到含 MTP 的配置再开会话;
- open 重试 3 次(每次新开 UsbDeviceConnection,间隔 700ms),失败文案带排查指引:
  关后台文件管理/Mimo/互传(疑 ROM 自带 MTP host 抢占接口)→ 重启相机 → 截图日志反馈。

验证:analyze 0 错误(余 7 条 info 均为旧代码风格提示);flutter test 44/44 全绿
(widget_test 适配 UsbController 常驻轮询计时器 —— 测试体末尾 stop();flutter_test 的
挂起 Timer 不变量在 tearDown 之前检查,tearDown 里停太晚);release 47.5MB;模拟器回归
截图:相机页签(连接卡 + 手机上 8 含 DJI 归位文件)、内部页签(chips 全部 4/Camera 3/
Movies 1)。真机待验:MTP open —— 若新包仍失败,状态卡的错误信息会包含接口描述符,
凭截图即可判定是"相机不在 MTP 模式"(无 6/1/1 接口)还是"会话建立失败"(有接口但
open 假,疑似 ROM 组件抢占)。

### D36(真机诊断一锤定音:相机无 MTP,转 USB 直连三路探测 + 分源口径修正,同日)

真机截图带回接口描述符,判定性结论:**Osmo Action 4 对手机不枚举 MTP**。实际枚举
(VID:2CA3 PID:0020 单配置):`224/1/3 + 10/0/0` = RNDIS 网络对(USB 网卡),
`8/6/80` = USB 大容量存储(MSC,即 SD 卡 U 盘模式),`255/67/1 ×6` = DJI 私有 bulk
数据接口(DUML 数据链路,与 DJI Assistant 同路)。此前"MTP 可行"的判断对 Action 4
不成立 —— 它在 PC 上也是盘符模式。相机屏"连接成功"即此复合模式。

**应对:三层探测自动跑**(open 失败即触发,30s 限频,结果进相机页日志,用户截图即可定路线):
①**存储卷**(最优解):StorageManager 枚举卷,可移动卷尝试 File(DCIM).listFiles ——
  Android 原生支持 OTG U 盘,相机 SD 卡若已挂载则可直读,无需 MTP/DUML;
  同时列 MediaStore 各卷视频计数(USB 卷若被扫描,文件会出现在对应卷);
②**网络接口**:RNDIS(usb0/rndis0)是否拿到 IP —— 有则可整体复用无线版
  HTTP+DUML-over-UDP 栈(仅换传输层);
③**DUML bulk 探测**:逐接口 claim(force) → bulkTransfer 发 DUML 帧(CRC8 init 0x77
  poly 0x8C / CRC16 init 0x3692 poly 0x8408,与 osmosis DjiMessage 同构;session-ping
  0xF002 + get-version 0x0102 两发)→ 听应答并记十六进制头 —— 哪条接口应答即 DUML
  数据链路,下一步实现 DUML-over-USB。

**分源口径修正**(用户:"相机素材页面为啥会显示手机上的素材?不然为啥要区分内外?"):
「相机素材」= 相机内文件(UsbFile 直连显示,连接后出现,未连接只有引导文案,不再有
「手机上」区域);「内部素材」= 手机上全部视频,目录 chips 自然覆盖 DJI/ToLive/动图 等
(导出成品以 ToLive/动图 目录出现在内部素材)。isCameraSource 路径启发式删除 ——
分源回归数据来源本身(在相机里 vs 在手机上)。
日志框扩容至 30 行(探测输出 ~20 行,8 行装不下)。

验证:analyze 0 错误;flutter test 39/39 全绿(chips 同数量条目次序不保证 —— Dart sort
非稳定,断言改计数敏感);release 47.5MB;模拟器回归:相机页签 = 连接卡 + 「连接相机后,
相机内的素材会显示在这里」,内部页签 = 全部 12 + Camera/DJI/ToLive 动图等 chips。
真机下一步:插线 → 相机页日志三段探测输出截图 → 按 ①②③ 哪条通选实现路线:
①通 = 直读挂载的 SD 卡(最优);②通 = RNDIS 网络复用无线栈;③通 = DUML-over-USB。

### D37(素材库支持全选,同日)

两个页签各加全选:AppBar 右上新增 checklist 按钮(排序按钮左侧),作用范围 =
**当前页签当前筛选下可见的素材** —— 内部素材全选 → FAB「导出动图 (N)」批量导出;
相机素材全选 → FAB「拉取所选 (N)」逐个拉取入库(卡片转圈,完成后清空选择并提示
成功数)。已全选时再点一次即取消全选。交互细节:多选态下轻点卡片 = 切换选中(原
"轻点预览"暂让位,清空选择后恢复),长按 = 切换选中;切换页签清空两份选择
(_selected 路径集 / _camSelected 句柄集);状态行在多选态显示「已选 N 个」。
验证:analyze 0 错误;39/39 全绿;release 47.5MB;模拟器截图:内部页签点全选 →
已选 12 个 + FAB 导出动图 (12) + 全卡片选中态。

### D38(挂载即连接 + 分源按存储卷 + 并发导出/FAB 进度条,同日)

用户反馈"内部素材里能看到相机素材了,但相机素材页签还显示连接不上" —— 这印证了
D36 的判定:相机以 MSC(U 盘)模式枚举,**Android 系统会自动挂载它的 SD 卡并把文件
扫进 MediaStore**(真机上内部素材里出现的就是挂载卷的内容)。据此把挂载路径升级为
一等公民,相机连接不再依赖 MTP:

①**listVideos 全卷扫描**(MainActivity):主存储查询后,按 DATA 路径打卷标
  (/storage/<uuid>/ 开头且非 emulated → removable,兼容 ROM 把 OTG 存储扫进主卷的
  情况);再查 MediaStore.getExternalVolumeNames 里每个非主卷的视频表;最后对已挂载
  可移动卷 DCIM 树直扫(深 ≤3,File API,FUSE 对媒体文件放行)兜底。三级来源按
  (filename,size) 去重,行带 volume 字段。
②**分源 = 卷**:MediaCard.volume != external_primary → 相机素材页签(海报/预览/导出
  全功能,文件就在挂载卷上直读);internal 页签只剩主存储行。isCameraSource 启发式
  彻底退出。
③**挂载即连接**:UsbBridge.detect 返回 mountedDir(已挂载且含 DCIM 的可移动卷);
  UsbController 检测到 mountedDir 直接置 connected("已连接(存储挂载)"),跳过权限/
  MTP —— 不再出现"相机明明能读却显示连接失败"。相机页签检测到挂载自动补扫。
  MTP 会话仅在挂载不存在时才尝试(仍失败则走 D36 三层探测)。
④**并发导出 + FAB 进度条**(用户要求):exportAll 改 3 路工人池(素材级并行,
  共享游标取号;临时产物按序号命名防并发互踩),MainActivity 媒体池 2→4 线程,
  RecordsStore.append 走串行链防 JSONL 交叉写坏;导出中 FAB 变 200px 宽按钮,
  左→右填充表示 done/total,文案「导出中 N/M」。
⑤全选作用域修正:相机素材页签挂载素材的全选 = 批量导出(与内部素材同语义),
  仅 USB 清单模式才 = 批量拉取。

验证:analyze 0 错误 0 警告;39/39 全绿;release 47.6MB;模拟器 e2e:全选 12 →
导出 → FAB「导出中 0/12 → 2/12」(左侧灰色填充可见)→ 完成 12 对全部落
DCIM/ToLive/动图(2→14)无冲突 → 自动重扫 chips 更新(全部 22/ToLive 动图 14)。
真机待验:插线 → detect.mountedDir 命中 → 相机素材页签直接显示 SD 卡素材 →
预览(挂载路径 video_player/MediaExtractor 直读)→ 导出。
坑:MainActivity 新增代码用了 Context 没 import(编译失败一次);Flutter 应用在
uiautomator dump 下语义树偶尔全空/双侧高亮,属 dump 工具问题非应用缺陷 —— e2e
坐标改用 dump 得到的精确 bounds。

### D39(局域网发送:PC → 手机相册,扫码配对,同日)

用户需求:导出的动图不再"用线拷到手机二次操作",经局域网 WebSocket 直推手机相册,
支持扫码连接。方案三轮收敛(v1 直写 DCIM → v2 下载目录+日期子目录 → 定案回直写
DCIM,详见 docs/lan-send-alignment.md)—— 关键判定:接收端必须能写 MediaStore 才能
让 vivo 同名配对成实况,浏览器做不到,App 接收端直写 DCIM 即闭环,无需绕 Downloads。

**PC 端(src-tauri)**:
①lan.rs:axum(ws) 常驻服务,固定端口 47123(settings.lanPort),token 门禁
  (settings.lanToken 首启生成持久,LanHub.update_token 支持重置);单会话
  (新连接挤掉旧的,Notify 唤醒旧读循环 + generation 指针防误清新连接)。
②协议:JSON 控制帧(hello/welcome/send-start/ready/pair-done/send-done)+
  512KB 二进制块顺序单流;**收 pair-done 才发下一对** —— 进度节拍=落库节拍,
  天然限速;清单按对装配(jpg 前导),缺文件对直接进 failed 不进协议。
③多网卡:lan_ips() 默认路由出口 IP 优先 + 私网 IPv4 去重(≤4 个)进 QR 载荷,
  手机逐个试连;QR 用 qrcode crate 出 SVG,前端 @html 直渲,零 npm 依赖。
④命令:lan_info(QR/连接态)/lan_send(按 cliplet id 发送,SEND_BUSY 防重入)/
  lan_reset_token;record_export 改回行 id,ExportReport.newIds 供导出后自动发送
  (settings.autoSend,默认关,手机未连则静默跳过)。
⑤前端:新增「发送手机」页 —— 未连接显示大 QR + 手动输入信息(IP 列表:端口 +
  配对码)+ 重置配对码;已连接显示成品表多选 + 发送按钮 + 进度条 + 结果文案;
  lan-event 事件(phone/send-progress/send-done)驱动状态;设置页加自动发送开关。

**手机端(mobile)**:
①扫码页(scan_page.dart):素材库 AppBar 新增「电脑」入口;mobile_scanner 扫
  tolive://lan?token&port&ips(非本应用码忽略);右上切换手动输入(配对记忆回填,
  同一入口服务扫码失败兜底与模拟器 e2e);断开/退出页面即断连(v1 不做后台接收)。
②lan_receiver.dart:ws 客户端按清单顺序收字节落临时文件,收齐一对 →
  writePairChecked → 相册,回 pair-done;配对信息 welcome 后才落盘(错 token 不记);
  keepScreenOn(接收中 FLAG_KEEP_SCREEN_ON);临时件收尾清理。
③MainActivity:writePairChecked(去重:同名同大小整对 skip;同名不同大小 _N 顺延,
  sizesInRel 跨图片/视频两集合查);keepScreenOn 走主线程特判(mediaExecutor 外)。

**验证**:cargo test 41/41(含 lan.rs 4 条:私网过滤/QR 载荷+SVG/ws 全协议冒烟
—— 模拟手机客户端走完 hello→welcome→send-start→400KB 收流→pair-done→send-done
与错 token 拒绝);flutter test 44/44(LanQr.parse 边界 + copyWith 语义 + 存量回归);
analyze 0 错;svelte-check 0 错;release:桌面 13.7MB / 手机 68MB(mobile_scanner
MLKit 增量 ~20MB)。模拟器 e2e 用 examples/lan_host(**真实 lan.rs**,非 mock):
手动输入 10.0.2.2:47133 连入 → 一对成品字节级落 DCIM/ToLive/动图(MediaStore 行 +
磁盘字节数双验证)→ 重发同对 skip=1 无重复行;新桌面 exe 冒烟:47123 监听 +
settings 三字段持久化。

**坑**:①cargo 管道 `| tail` 吞退出码,旧 exe 被用户运行导致链接"拒绝访问 os error 5"
—— build 后必须核对产物时间戳,覆盖前先 taskkill;②uiautomator dump 在相机预览页
静默失败,pull 到陈旧 ui.xml 造成"按钮没反应"假象 —— 相机页验证一律 screencap;
③WebSocket.connect 超时抛异常后状态机没退出 connecting,UI 卡死「连接中…」——
catch 里必须置 error 态才能重试;④emulator→宿主机走 10.0.2.2(host loopback),
Windows 防火墙不拦 loopback,真机 Wi-Fi 才需放行防火墙;⑤**裸 `cargo build --release`
产出的桌面 exe 是"开发模式"**(tauri 2 生产模式由 custom-protocol feature 门控,
lib.rs:318 `!cfg!(feature = "custom-protocol")`),webview 去连 devUrl localhost:5173
报 ERR_CONNECTION_REFUSED —— 正确构建 = `npm run tauri build`(CLI 自动带 feature)
或 `cargo build --release --features tauri/custom-protocol`;bat 提示已改。

真机清单:同一 Wi-Fi → PC「发送手机」出码 → 手机扫码/手动连 → PC 勾成品发送 →
手机相册 DCIM/ToLive/动图 出现同名对 → vivo 相册识别实况(终验收)。

**D39 addendum(用户反馈"没有自动扫码连接",同日)**:对齐稿承诺的「配对记忆免扫,
自动重连」此前只做成了输入框回填 —— 补齐:①ScanPage 打开即 `autoConnect()`,读配对
记忆逐个试连全部候选 IP(QR 的 ips 列表现在随配对一起持久化);②相机权限改为进页
主动申请(此前 mobile_scanner 静默黑屏,真机上一脸懵),拒绝则自动切手动输入并给
「去系统设置授权」按钮;③任务完成后的结果文案在主机断开时保留,不再被「电脑已断开」
冲掉。e2e 复验:冷启动 app → 点开「电脑」页 → 零操作自动连入 lan_host 并收落
cover2 对(ok=1),MediaStore 行 + 截图双确认。

**扫码链路修复(用户反馈"app 没有自动扫描二维码的内容",同日)**:审计发现两处 ——
①**并发权限申请打架**:页面自己 `Permission.camera.request()` 与 mobile_scanner
`start()` 内置的权限请求同时跑,其中一路会立即拿到 denied,插件从此不再恢复,
取景器黑屏扫不出码(真机翻车主因)→ 撤掉页面侧申请,权限交给插件;出错经
`errorBuilder` 兜底(重试扫码 = 重新挂载 controller / 去系统设置授权 / 改手动输入)。
②**失败后重扫被闩锁吞掉**:`_submitted` 一旦置 true 不复位,首次连接失败后再扫
二维码永远被忽略 → 监听状态机,落回 error/idle 即解除闩锁。
另:LanQr.parse 加真实载荷格式回归测试(16 hex token / 多 IP / 尾逗号),46/46;
PC 端 QR 放大到 260px 提升真机扫距。真机验证项:对准 PC 二维码应 1-2s 内触发连接。
