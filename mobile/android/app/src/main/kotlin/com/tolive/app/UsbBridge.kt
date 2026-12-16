package com.tolive.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbManager
import android.mtp.MtpConstants
import android.mtp.MtpDevice
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * 有线(MTP)直连桥:相机 USB-C ↔ 手机 OTG,标准 android.mtp 公开 API。
 * 与无线链路(BLE/DUML/WiFi)完全独立;对相机只读不写——枚举 DCIM 下的视频,
 * importFile 流式导入到手机相册 DCIM/ToLive/原片/。
 *
 * 关键公开 API(本地 android-37 jar javap 核对过):
 * - MtpDevice.open(UsbDeviceConnection) / importFile(handle, destPath) 流式落盘
 * - getStorageIds/getStorageInfo(内置存储 + SD 卡,对应无线版 storage={0|1})
 * - getObjectHandles/getObjectInfo(遍历 DCIM 树)+ getThumbnail(未用:v1 列表不带缩略图)
 */
object UsbBridge {
    private const val CHANNEL = "tolive/usb"
    private const val ACTION_USB_PERMISSION = "com.tolive.app.USB_PERMISSION"

    /// DJI 的 USB vendor id(0x2CA3);兜底再匹配厂商名
    private const val VENDOR_DJI = 0x2CA3
    private val IMPORT_DIR = Environment.DIRECTORY_DCIM + "/ToLive/原片"
    private const val WALK_MAX_DEPTH = 5

    private lateinit var appCtx: Context
    private var channel: MethodChannel? = null

    /// MTP 会话串行化:所有 mtp.* 同步 IPC 都压到这个单线程,绝不挡主线程
    private val executor = Executors.newSingleThreadExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())

    private var mtp: MtpDevice? = null
    private var conn: UsbDeviceConnection? = null
    private var device: UsbDevice? = null

    fun register(context: Context, messenger: BinaryMessenger) {
        appCtx = context.applicationContext
        channel = MethodChannel(messenger, CHANNEL).apply {
            setMethodCallHandler { call, result ->
                when (call.method) {
                    "detect" -> post(result) { detect() }
                    "requestPermission" -> post(result) {
                        requestPermissionBlocking(call.argument<Number>("timeoutMs")?.toLong() ?: 25_000L)
                    }
                    "open" -> post(result) { openLocked() }
                    "listFiles" -> post(result) { listFilesLocked() }
                    "import" -> post(result) {
                        importLocked(
                            (call.argument<Number>("handle") ?: 0).toInt(),
                            (call.argument<Number>("size") ?: 0).toLong(),
                            call.argument<String>("name") ?: "",
                        )
                    }
                    "importAll" -> post(result) {
                        @Suppress("UNCHECKED_CAST")
                        importAllLocked(
                            (call.arguments as? Map<String, Any?>)?.get("files") as? List<Map<String, Any?>>
                                ?: emptyList()
                        )
                    }
                    "close" -> post(result) { closeLocked() }
                    "probe" -> post(result) { probe() }
                    else -> result.error("usb", "未实现的方法:${call.method}", null)
                }
            }
        }
        // 拔线:关会话并通知 Dart(系统保护广播)
        ContextCompatUsb.register(
            appCtx,
            object : BroadcastReceiver() {
                override fun onReceive(c: Context, i: Intent) {
                    val d = i.getParcelableExtra<UsbDevice>(UsbManager.EXTRA_DEVICE) ?: return
                    if (device?.deviceId != d.deviceId) return
                    executor.execute { closeLocked() }
                    emit(mapOf("type" to "detached"))
                }
            },
            IntentFilter(UsbManager.ACTION_USB_DEVICE_DETACHED),
        )
    }

    /// 统一:切后台线程跑,结果回主线程;异常转通道 error
    private inline fun post(result: MethodChannel.Result, crossinline body: () -> Any?) {
        executor.execute {
            try {
                val out = body()
                toMain { result.success(out) }
            } catch (e: Exception) {
                toMain { result.error("usb", e.message ?: e.toString(), null) }
            }
        }
    }

    private fun toMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else mainHandler.post(block)
    }

    private fun emit(map: Map<String, Any?>) {
        val ch = channel ?: return
        toMain { ch.invokeMethod("event", map) }
    }

    private fun usbManager(): UsbManager =
        appCtx.getSystemService(Context.USB_SERVICE) as UsbManager

    private fun findDji(): UsbDevice? {
        for (d in usbManager().deviceList.values) {
            if (d.vendorId == VENDOR_DJI) return d
            if (d.manufacturerName?.contains("DJI", ignoreCase = true) == true) return d
        }
        return null
    }

    private fun detect(): Map<String, Any?> {
        val d = findDji()
        return mapOf(
            "found" to (d != null),
            "name" to (d?.productName ?: d?.manufacturerName ?: ""),
            "hasPermission" to (d != null && usbManager().hasPermission(d)),
            "desc" to (d?.let { describe(it) } ?: ""),
            // D38:挂载的相机存储(MSC 模式下系统自动挂载)——挂载即连接,无需 MTP
            "mountedDir" to findMountedCameraDir(),
        )
    }

    /// 已挂载且含 DCIM 的可移动卷根目录(相机的 SD 卡);没有返回 null
    private fun findMountedCameraDir(): String? {
        val sm = appCtx.getSystemService(Context.STORAGE_SERVICE) as android.os.storage.StorageManager
        for (v in sm.storageVolumes) {
            if (!v.isRemovable || v.state != Environment.MEDIA_MOUNTED) continue
            val dir = v.directory ?: continue
            if (java.io.File(dir, "DCIM").isDirectory) return dir.absolutePath
        }
        return null
    }

    /// 设备描述符摘要:排障关键 —— MTP 会话建立失败时先看相机到底枚举了什么接口
    private fun describe(d: UsbDevice): String {
        val sb = StringBuilder()
        sb.append("${d.productName ?: "?"} VID:%04X PID:%04X 配置${d.configurationCount} 接口:"
            .format(d.vendorId, d.productId))
        for (ci in 0 until d.configurationCount) {
            val cfg = d.getConfiguration(ci)
            for (ii in 0 until cfg.interfaceCount) {
                val f = cfg.getInterface(ii)
                sb.append(" [c$ci ${f.interfaceClass}/${f.interfaceSubclass}/${f.interfaceProtocol}/ep${f.endpointCount}]")
            }
        }
        return sb.toString()
    }

    private fun isMtpInterface(f: android.hardware.usb.UsbInterface): Boolean =
        (f.interfaceClass == 6 || f.interfaceClass == 255) &&
            f.interfaceSubclass == 1 && f.interfaceProtocol == 1 && f.endpointCount >= 2

    /// 相机当前是否枚举出 MTP 接口(标准 PTP/MTP = 6/1/1,厂商特定 255/1/1)
    private fun mtpInterface(d: UsbDevice): android.hardware.usb.UsbInterface? {
        for (ci in 0 until d.configurationCount) {
            val cfg = d.getConfiguration(ci)
            for (ii in 0 until cfg.interfaceCount) {
                val f = cfg.getInterface(ii)
                if (isMtpInterface(f)) return f
            }
        }
        return null
    }

    private fun requestPermissionBlocking(timeoutMs: Long): Boolean {
        val d = findDji() ?: return false
        val mgr = usbManager()
        if (mgr.hasPermission(d)) {
            device = d
            return true
        }
        val latch = CountDownLatch(1)
        var granted = false
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                granted = i.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false) &&
                    i.getParcelableExtra<UsbDevice>(UsbManager.EXTRA_DEVICE)?.deviceId == d.deviceId
                latch.countDown()
            }
        }
        ContextCompatUsb.register(appCtx, receiver, IntentFilter(ACTION_USB_PERMISSION))
        // 权限回执带 extras,S+ 的 PendingIntent 必须可变
        val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val pi = PendingIntent.getBroadcast(
            appCtx, 0,
            Intent(ACTION_USB_PERMISSION).setPackage(appCtx.packageName),
            flags,
        )
        mgr.requestPermission(d, pi)
        latch.await(timeoutMs, TimeUnit.MILLISECONDS)
        runCatching { appCtx.unregisterReceiver(receiver) }
        if (mgr.hasPermission(d)) device = d
        return mgr.hasPermission(d)
    }

    private fun openLocked(): Map<String, Any?> {
        closeLocked()
        val d = device ?: findDji() ?: throw IllegalStateException("未发现 DJI USB 设备")
        device = d
        val mgr = usbManager()
        if (!mgr.hasPermission(d)) throw IllegalStateException("缺少 USB 权限")
        val desc = describe(d)
        // 预检:相机没枚举 MTP 接口时 open 必然失败,直接给出可操作提示
        mtpInterface(d)
            ?: throw IllegalStateException(
                "相机未提供 MTP 接口($desc)——请看相机屏幕 USB 提示选『传输文件/MTP』,或重启相机后重插"
            )
        // MTP 接口若不在默认配置(第 0 个)里,先切到含 MTP 的配置再开会话
        runCatching {
            val zero = d.getConfiguration(0)
            val zeroHasMtp = (0 until zero.interfaceCount).any { isMtpInterface(zero.getInterface(it)) }
            if (!zeroHasMtp) {
                for (ci in 1 until d.configurationCount) {
                    val cfg = d.getConfiguration(ci)
                    if ((0 until cfg.interfaceCount).any { isMtpInterface(cfg.getInterface(it)) }) {
                        mgr.openDevice(d)?.let { c ->
                            runCatching { c.setConfiguration(cfg) }
                            runCatching { c.close() }
                        }
                        break
                    }
                }
            }
        }
        var lastErr = "MTP 会话建立失败"
        for (attempt in 1..3) {
            val c = mgr.openDevice(d)
            if (c == null) {
                lastErr = "openDevice 失败(接口被其他应用占用?)"
            } else {
                val m = MtpDevice(d)
                if (m.open(c)) {
                    conn = c
                    mtp = m
                    val infos = (m.storageIds ?: IntArray(0)).filter { it != -1 }.mapNotNull { sid -> m.getStorageInfo(sid) }
                    return mapOf(
                        "name" to (m.deviceInfo?.model ?: d.productName ?: "DJI 相机"),
                        "storages" to infos.map { s ->
                            mapOf(
                                "id" to s.storageId,
                                "description" to (s.description ?: "存储 ${s.storageId}"),
                                "maxCapacity" to s.maxCapacity,
                                "freeSpace" to s.freeSpace,
                            )
                        },
                    )
                }
                runCatching { c.close() }
                lastErr = "MTP 会话建立失败($desc)"
            }
            if (attempt < 3) Thread.sleep(700)
        }
        throw IllegalStateException(
            "$lastErr——排查:①关掉后台可能抢占相机的应用(文件管理/Mimo/互传) ②重启相机再插 ③仍失败请把本页日志截图反馈"
        )
    }

    private fun listFilesLocked(): List<Map<String, Any?>> {
        val m = mtp ?: throw IllegalStateException("MTP 未连接")
        val out = mutableListOf<Map<String, Any?>>()
        for (sid in m.storageIds ?: IntArray(0)) {
            if (sid == -1) continue
            walk(m, sid, 0, "", 0, out)
        }
        out.sortByDescending { it["mtime"] as Long }
        return out
    }

    private fun walk(
        m: MtpDevice,
        sid: Int,
        parent: Int,
        prefix: String,
        depth: Int,
        out: MutableList<Map<String, Any?>>,
    ) {
        if (depth > WALK_MAX_DEPTH) return
        val handles = m.getObjectHandles(sid, 0, parent) ?: return
        for (h in handles) {
            val info = m.getObjectInfo(h) ?: continue
            val name = info.name ?: continue
            val path = if (prefix.isEmpty()) name else "$prefix/$name"
            if (info.format == MtpConstants.FORMAT_ASSOCIATION) {
                walk(m, sid, h, path, depth + 1, out)
            } else if (name.endsWith(".mp4", ignoreCase = true)) {
                out.add(
                    mapOf(
                        "handle" to h,
                        "storageId" to sid,
                        "name" to name,
                        "path" to path,
                        "size" to info.compressedSizeLong,
                        "mtime" to info.dateModified, // 秒
                    )
                )
            }
        }
    }

    /// importFile 流式落盘到应用缓存 → MediaStore 入库手机相册 → 返回本地路径
    private fun importLocked(handle: Int, size: Long, name: String): Map<String, Any?> {
        val m = mtp ?: throw IllegalStateException("MTP 未连接")
        val tmp = File(appCtx.cacheDir, "mtp_${System.currentTimeMillis()}_$name")
        try {
            val ok = m.importFile(handle, tmp.absolutePath)
            if (!ok || !tmp.exists() || tmp.length() == 0L) {
                throw IllegalStateException("导入失败:$name")
            }
            val uri = insertIntoGallery(tmp, name)
            val path = queryDataPath(uri) ?: uri.toString()
            return mapOf("path" to path, "name" to name, "size" to tmp.length())
        } finally {
            tmp.delete()
        }
    }

    private fun importAllLocked(files: List<Map<String, Any?>>): Int {
        var done = 0
        val total = files.size
        for ((i, f) in files.withIndex()) {
            val name = f["name"] as? String ?: continue
            val handle = (f["handle"] as? Number)?.toInt() ?: continue
            val size = (f["size"] as? Number)?.toLong() ?: 0L
            emit(mapOf("type" to "importProgress", "done" to i, "total" to total, "name" to name, "ok" to true))
            try {
                importLocked(handle, size, name)
                done++
            } catch (e: Exception) {
                // 单个失败不中断整批:继续,失败名单经事件同步给 Dart
                android.util.Log.w("ToLive", "import $name failed: ${e.message}")
                emit(mapOf("type" to "importProgress", "done" to i, "total" to total, "name" to name, "ok" to false))
            }
        }
        return done
    }

    private fun insertIntoGallery(src: File, display: String): Uri {
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, display)
            put(MediaStore.MediaColumns.MIME_TYPE, "video/mp4")
            put(MediaStore.MediaColumns.RELATIVE_PATH, IMPORT_DIR)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val resolver = appCtx.contentResolver
        val uri = resolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values)
            ?: throw IllegalStateException("MediaStore 插入失败:$display")
        try {
            resolver.openOutputStream(uri)?.use { os ->
                src.inputStream().use { it.copyTo(os) }
            } ?: throw IllegalStateException("输出流打开失败:$display")
            resolver.update(
                uri,
                ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) },
                null, null,
            )
            return uri
        } catch (e: Exception) {
            resolver.delete(uri, null, null)
            throw e
        }
    }

    private fun queryDataPath(uri: Uri): String? =
        appCtx.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns.DATA), null, null, null)
            ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }

    private fun closeLocked() {
        runCatching { mtp?.close() }
        runCatching { conn?.close() }
        mtp = null
        conn = null
    }

    /// USB 直连探测(D36):真机实测相机以「MSC + RNDIS + 6 条 DJI 私有接口」枚举,无 MTP。
    /// 本探测回答三个问题,结果直接进相机页日志:
    /// ①相机的 SD 卡是否已作为 U 盘挂载(挂了即可直接读文件,最优解,无需 MTP/DUML);
    /// ②RNDIS 网络是否拿到 IP(拿到则可复用无线版 HTTP/DUML-over-UDP 栈);
    /// ③DJI 私有 bulk 接口哪条回 DUML 帧(备选:DUML over USB,与 DJI Assistant 同路)。
    private fun probe(): List<String> {
        val out = mutableListOf<String>()
        out.add("── 存储卷 ──")
        runCatching {
            val sm = appCtx.getSystemService(Context.STORAGE_SERVICE) as android.os.storage.StorageManager
            for (v in sm.storageVolumes) {
                val dir = v.directory?.absolutePath ?: "-"
                out.add(
                    "卷\"${v.getDescription(appCtx)}\" state=${v.state} removable=${v.isRemovable}" +
                        " uuid=${v.uuid ?: "-"} dir=$dir"
                )
                if (v.isRemovable && v.state == Environment.MEDIA_MOUNTED && v.directory != null) {
                    val dcim = java.io.File(v.directory, "DCIM")
                    val entries = runCatching { dcim.listFiles() }.getOrNull()
                    if (entries == null) {
                        out.add("  DCIM 列目录失败(FUSE 拒绝)")
                    } else {
                        out.add("  DCIM ${entries.size} 项: ${entries.take(6).joinToString(",") { it.name }}")
                    }
                }
            }
        }.onFailure { out.add("存储卷枚举失败:${it.message}") }
        runCatching {
            for (name in MediaStore.getExternalVolumeNames(appCtx)) {
                val uri = MediaStore.Video.Media.getContentUri(name)
                var n = 0
                appCtx.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns._ID), null, null, null)
                    ?.use { c -> n = c.count }
                out.add("MediaStore[$name] 视频 $n")
            }
        }
        out.add("── 网络接口 ──")
        runCatching {
            val e = java.net.NetworkInterface.getNetworkInterfaces()
            while (e.hasMoreElements()) {
                val ni = e.nextElement()
                val addrs = ni.inetAddresses.toList().filter { !it.isLoopbackAddress }
                    .joinToString(",") { it.hostAddress ?: "?" }
                out.add("${ni.name}: ${if (addrs.isEmpty()) "(无 IP)" else addrs}")
            }
        }
        out.add("── DUML 探测 ──")
        val d = device ?: findDji() ?: return out + listOf("未发现设备")
        val mgr = usbManager()
        if (!mgr.hasPermission(d)) return out + listOf("缺少 USB 权限")
        // 与 osmosis OsmoCommands 同构:Mimo 开场帧 + 版本查询,各试一发
        val frames = listOf(
            "session-ping" to dumlFrame(0xF002, 0x802B, 0x00, 0x2B, byteArrayOf(0x01, 0x01)),
            "get-version" to dumlFrame(0x0102, 0x8000, 0x00, 0x01, ByteArray(0)),
        )
        val c = mgr.openDevice(d)
        if (c == null) return out + listOf("openDevice 失败")
        try {
            for (ii in 0 until d.interfaceCount) {
                val f = d.getInterface(ii)
                var inEp: android.hardware.usb.UsbEndpoint? = null
                var outEp: android.hardware.usb.UsbEndpoint? = null
                for (ei in 0 until f.endpointCount) {
                    val ep = f.getEndpoint(ei)
                    if (ep.type == android.hardware.usb.UsbConstants.USB_ENDPOINT_XFER_BULK) {
                        if (ep.direction == android.hardware.usb.UsbConstants.USB_DIR_IN) inEp = ep
                        if (ep.direction == android.hardware.usb.UsbConstants.USB_DIR_OUT) outEp = ep
                    }
                }
                val claimed = runCatching { c.claimInterface(f, true) }.getOrDefault(false)
                val line = StringBuilder(
                    "接口#$ii ${f.interfaceClass}/${f.interfaceSubclass}/${f.interfaceProtocol}" +
                        " ep${f.endpointCount}${if (claimed) " 已占用" else " 占用失败"}"
                )
                if (claimed && inEp != null && outEp != null) {
                    for ((tag, frame) in frames) {
                        val wr = runCatching { c.bulkTransfer(outEp, frame, frame.size, 600) }.getOrNull()
                        if (wr == null || wr <= 0) {
                            line.append(" [$tag 写失败]")
                            continue
                        }
                        val buf = ByteArray(512)
                        var resp = -1
                        for (t in 0 until 3) {
                            val r = runCatching { c.bulkTransfer(inEp, buf, buf.size, 700) }.getOrNull()
                            if (r != null && r > 0) {
                                resp = r
                                break
                            }
                        }
                        if (resp > 0) {
                            val hexHead = buf.take(resp.coerceAtMost(24)).joinToString("") { "%02X".format(it) }
                            line.append(" [$tag→${resp}B $hexHead]")
                        } else {
                            line.append(" [$tag 写成功无响应]")
                        }
                    }
                }
                out.add(line.toString())
                runCatching { c.releaseInterface(f) }
            }
        } finally {
            runCatching { c.close() }
        }
        return out
    }

    /// DUML 帧构造(与 osmosis DjiMessage 同构:SOF+len+ver+CRC8+target+id+type+payload+CRC16)
    private fun dumlFrame(target: Int, id: Int, cmdSet: Int, cmdId: Int, payload: ByteArray): ByteArray {
        val type = 0x40 or (cmdSet shl 8) or (cmdId shl 16)
        val body = ByteArray(11 + payload.size)
        body[0] = 0x55
        body[1] = (13 + payload.size).toByte()
        body[2] = 0x04
        body[3] = crc8(body.copyOfRange(0, 3)).toByte()
        body[4] = (target and 0xFF).toByte()
        body[5] = ((target shr 8) and 0xFF).toByte()
        body[6] = (id and 0xFF).toByte()
        body[7] = ((id shr 8) and 0xFF).toByte()
        body[8] = (type and 0xFF).toByte()
        body[9] = ((type shr 8) and 0xFF).toByte()
        body[10] = ((type shr 16) and 0xFF).toByte()
        payload.copyInto(body, 11)
        val crc = crc16(body)
        return body + byteArrayOf((crc and 0xFF).toByte(), ((crc shr 8) and 0xFF).toByte())
    }

    /// CRC-8/DJI:reflected init=0x77 poly=0x8C(osmosis DjiCrc 同款)
    private fun crc8(data: ByteArray): Int {
        var crc = 0x77
        for (b in data) {
            crc = crc xor (b.toInt() and 0xFF)
            repeat(8) { crc = if ((crc and 0x01) != 0) (crc ushr 1) xor 0x8C else crc ushr 1 }
        }
        return crc and 0xFF
    }

    /// CRC-16/DJI:reflected init=0x3692 poly=0x8408
    private fun crc16(data: ByteArray): Int {
        var crc = 0x3692
        for (b in data) {
            crc = crc xor (b.toInt() and 0xFF)
            repeat(8) { crc = if ((crc and 0x01) != 0) (crc ushr 1) xor 0x8408 else crc ushr 1 }
        }
        return crc and 0xFFFF
    }
}

/// API 33 起动态接收器必须显式声明导出性(targetSdk 34+ 强制);自定义权限回执
/// 广播不是系统广播,必须 EXPORTED 才能可靠收到 UsbManager 的回执。
private object ContextCompatUsb {
    fun register(ctx: Context, receiver: BroadcastReceiver, filter: IntentFilter) {
        if (Build.VERSION.SDK_INT >= 33) {
            ctx.registerReceiver(receiver, filter, Context.RECEIVER_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            ctx.registerReceiver(receiver, filter)
        }
    }
}
