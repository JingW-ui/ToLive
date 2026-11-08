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
