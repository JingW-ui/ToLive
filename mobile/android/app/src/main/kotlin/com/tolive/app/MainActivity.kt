package com.tolive.app

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.MediaMuxer
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.view.WindowManager
import androidx.documentfile.provider.DocumentFile
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.FileOutputStream
import java.nio.ByteBuffer
import kotlin.math.roundToInt

class MainActivity : FlutterActivity() {
    private companion object {
        const val REQ_PICK_DIR = 1001
    }

    /// 媒体操作走后台线程池:抽帧/切窗是百毫秒级阻塞调用,放主线程会拖死
    /// 素材库滚动(真机 1000 素材踩坑,D32);Result 回调必须回主线程。
    /// D38:导出改 3 路并发(Dart 侧工人池),池同步扩到 4。
    private val mediaExecutor = java.util.concurrent.Executors.newFixedThreadPool(4)

    /// 待返回的 SAF 目录选择结果(选择器回调异步回传)
    private var pendingDirResult: MethodChannel.Result? = null

    private fun launchDirPicker(result: MethodChannel.Result) {
        pendingDirResult = result
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
        intent.addFlags(
            Intent.FLAG_GRANT_READ_URI_PERMISSION or
                Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        )
        startActivityForResult(intent, REQ_PICK_DIR)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_PICK_DIR) return
        val res = pendingDirResult
        pendingDirResult = null
        val uri = data?.data
        if (uri == null) {
            res?.success(null)
            return
        }
        contentResolver.takePersistableUriPermission(
            uri,
            Intent.FLAG_GRANT_READ_URI_PERMISSION or
                Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        )
        val label = DocumentFile.fromTreeUri(this, uri)?.name
            ?: uri.lastPathSegment ?: "已选目录"
        res?.success(mapOf("treeUri" to uri.toString(), "label" to label))
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "tolive/media")
            .setMethodCallHandler { call, result ->
                if (call.method == "keepScreenOn") {
                    // 窗口标志只能在主线程设置(D39 接收页保持亮屏)
                    runOnUiThread {
                        if (call.argument<Boolean>("on") == true) {
                            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                        } else {
                            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                        }
                        result.success(true)
                    }
                    return@setMethodCallHandler
                }
                if (call.method == "pickDir") {
                    // SAF 目录选择器必须由 Activity 在主线程拉起(后台线程无法 startActivityForResult)
                    runOnUiThread { launchDirPicker(result) }
                    return@setMethodCallHandler
                }
                mediaExecutor.execute {
                    try {
                        val out = handleMediaCall(call)
                        runOnUiThread { result.success(out) }
                    } catch (e: Exception) {
                        runOnUiThread { result.error("media", e.message, null) }
                    }
                }
            }
        UsbBridge.register(this, flutterEngine.dartExecutor.binaryMessenger)
    }

    override fun onDestroy() {
        mediaExecutor.shutdown()
        super.onDestroy()
    }

    /// 媒体桥(桌面版命令的安卓对应面)—— 返回值统一由调用处回主线程:
    /// - listVideos:MediaStore 枚举 DCIM 下的视频(扫描,不解码)
    /// - extractGray:指定时刻缩放灰度帧(亮度 64×36 / 清晰度 160×90 探针共用)
    /// - extractCover:D27 海报模型,单帧 JPEG(480px)落缓存目录
    /// - cutWindow:关键帧对齐流复制(v1 零转码;osmosis 同款路线)
    /// - writePair:D13 vivo 同名配对,MediaStore 写 DCIM/ToLive
    private fun handleMediaCall(call: io.flutter.plugin.common.MethodCall): Any? {
        return when (call.method) {
            "listVideos" -> listVideos()
            "extractGray" -> extractGray(
                call.argument<String>("path")!!,
                (call.argument<Double>("tMs")!!).toLong(),
                call.argument<Int>("w")!!,
                call.argument<Int>("h")!!,
            )
            "extractCover" -> extractCover(
                call.argument<String>("path")!!,
                (call.argument<Double>("tMs")!!).toLong(),
                call.argument<String>("outPath")!!,
                call.argument<Int>("maxW") ?: 480,
            )
            "cutWindow" -> cutWindow(
                call.argument<String>("path")!!,
                (call.argument<Double>("startMs")!!).toLong(),
                (call.argument<Double>("endMs")!!).toLong(),
                call.argument<String>("outPath")!!,
            )
            "writePair" -> writePair(
                call.argument<String>("jpegPath")!!,
                call.argument<String>("mp4Path")!!,
                call.argument<String>("baseName")!!,
            )
            "writePairChecked" -> writePairChecked(
                call.argument<String>("jpegPath")!!,
                call.argument<String>("mp4Path")!!,
                call.argument<String>("baseName")!!,
                call.argument<String?>("relPath"),
                call.argument<String?>("treeUri"),
            )
            else -> throw IllegalStateException("未实现的方法:${call.method}")
        }
    }

    // ---------- listVideos ----------

    private fun listVideos(): List<Map<String, Any>> {
        android.util.Log.d("ToLive", "listVideos: query start")
        val out = mutableListOf<Map<String, Any>>()
        val seen = HashSet<String>() // name|size 去重(USB 卷行可能与主存储重复)

        fun addRow(row: Map<String, Any>) {
            if (seen.add("${row["filename"]}|${row["size"]}")) out.add(row)
        }

        // ① 主存储(MediaStore)。DATA 指向 /storage/<uuid>/ 的行 = 系统把 OTG 存储扫进了
        //    主卷(ROM 行为),按路径打 removable 标记,分源归相机素材(D38)。
        val proj = arrayOf(
            MediaStore.Video.Media._ID,
            MediaStore.Video.Media.DATA,
            MediaStore.Video.Media.DISPLAY_NAME,
            MediaStore.Video.Media.DURATION,
            MediaStore.Video.Media.SIZE,
            MediaStore.Video.Media.DATE_MODIFIED,
            MediaStore.Video.Media.RELATIVE_PATH,
        )
        contentResolver.query(
            MediaStore.Video.Media.EXTERNAL_CONTENT_URI,
            proj,
            null,
            null,
            "${MediaStore.Video.Media.DATE_MODIFIED} DESC",
        )?.use { c ->
            val iData = c.getColumnIndexOrThrow(MediaStore.Video.Media.DATA)
            val iName = c.getColumnIndexOrThrow(MediaStore.Video.Media.DISPLAY_NAME)
            val iDur = c.getColumnIndexOrThrow(MediaStore.Video.Media.DURATION)
            val iSize = c.getColumnIndexOrThrow(MediaStore.Video.Media.SIZE)
            val iDate = c.getColumnIndexOrThrow(MediaStore.Video.Media.DATE_MODIFIED)
            val iRel = c.getColumnIndexOrThrow(MediaStore.Video.Media.RELATIVE_PATH)
            while (c.moveToNext()) {
                val data = c.getString(iData) ?: continue
                val vol = if (data.startsWith("/storage/") && !data.startsWith("/storage/emulated/")) {
                    "removable"
                } else {
                    "external_primary"
                }
                addRow(
                    mapOf(
                        "path" to data,
                        "filename" to (c.getString(iName) ?: data.substringAfterLast('/')),
                        "durationMs" to c.getLong(iDur),
                        "size" to c.getLong(iSize),
                        "mtime" to c.getLong(iDate),
                        // v2 素材库目录筛选依据(如 DCIM/Camera/、DCIM/ToLive/原片/)
                        "bucket" to (c.getString(iRel) ?: ""),
                        "volume" to vol,
                    )
                )
            }
        }

        // ② 已挂载的可移动卷各自的 MediaStore 卷(API 29+ 会为 OTG 存储建独立卷)
        for (vol in MediaStore.getExternalVolumeNames(this)) {
            if (vol == "external_primary") continue
            runCatching {
                contentResolver.query(
                    MediaStore.Video.Media.getContentUri(vol),
                    proj,
                    null,
                    null,
                    "${MediaStore.Video.Media.DATE_MODIFIED} DESC",
                )?.use { c ->
                    val iData = c.getColumnIndexOrThrow(MediaStore.Video.Media.DATA)
                    val iName = c.getColumnIndexOrThrow(MediaStore.Video.Media.DISPLAY_NAME)
                    val iDur = c.getColumnIndexOrThrow(MediaStore.Video.Media.DURATION)
                    val iSize = c.getColumnIndexOrThrow(MediaStore.Video.Media.SIZE)
                    val iDate = c.getColumnIndexOrThrow(MediaStore.Video.Media.DATE_MODIFIED)
                    val iRel = c.getColumnIndexOrThrow(MediaStore.Video.Media.RELATIVE_PATH)
                    while (c.moveToNext()) {
                        val data = c.getString(iData) ?: continue
                        addRow(
                            mapOf(
                                "path" to data,
                                "filename" to (c.getString(iName) ?: data.substringAfterLast('/')),
                                "durationMs" to c.getLong(iDur),
                                "size" to c.getLong(iSize),
                                "mtime" to c.getLong(iDate),
                                "bucket" to (c.getString(iRel) ?: ""),
                                "volume" to vol,
                            )
                        )
                    }
                }
            }
        }

        // ③ 已挂载可移动卷直扫兜底:系统没收录时直接列目录(挂载路径 FUSE 对媒体文件放行)
        runCatching {
            val sm = getSystemService(Context.STORAGE_SERVICE) as android.os.storage.StorageManager
            for (v in sm.storageVolumes) {
                if (!v.isRemovable || v.state != Environment.MEDIA_MOUNTED) continue
                val root = v.directory ?: continue
                walkMp4(root, 0) { f ->
                    val rel = f.parentFile?.absolutePath
                        ?.removePrefix(root.absolutePath)
                        ?.trim('/') ?: ""
                    addRow(
                        mapOf(
                            "path" to f.absolutePath,
                            "filename" to f.name,
                            "durationMs" to 0L, // Dart 侧 mvhd 兜底
                            "size" to f.length(),
                            "mtime" to f.lastModified() / 1000,
                            "bucket" to rel,
                            "volume" to "removable",
                        )
                    )
                }
            }
        }
        android.util.Log.d("ToLive", "listVideos: ${out.size} rows")
        return out
    }

    /// 挂载卷 DCIM 树内 .mp4 直扫(深 ≤3)
    private fun walkMp4(dir: java.io.File, depth: Int, onHit: (java.io.File) -> Unit) {
        if (depth > 3) return
        val list = dir.listFiles() ?: return
        for (f in list) {
            if (f.isDirectory) {
                walkMp4(f, depth + 1, onHit)
            } else if (f.name.endsWith(".mp4", true)) {
                onHit(f)
            }
        }
    }

    // ---------- extractGray ----------

    /// 指定时刻抽帧 → 缩放到 w×h → 灰度字节(行主序)。取不到帧返回 null
    /// (上层按「读不到帧视为正常亮度」处理,与桌面版语义一致)。
    private fun extractGray(path: String, tMs: Long, w: Int, h: Int): ByteArray? {
        val r = MediaMetadataRetriever()
        return try {
            r.setDataSource(path)
            val bmp = r.getFrameAtTime(tMs * 1000, MediaMetadataRetriever.OPTION_CLOSEST)
                ?: return null
            grayBytes(bmp, w, h)
        } catch (e: Exception) {
            null
        } finally {
            r.release()
        }
    }

    private fun grayBytes(bmpIn: Bitmap, w: Int, h: Int): ByteArray {
        val bmp = if (bmpIn.width != w || bmpIn.height != h) {
            Bitmap.createScaledBitmap(bmpIn, w, h, true)
        } else {
            bmpIn
        }
        val n = w * h
        val px = IntArray(n)
        bmp.getPixels(px, 0, w, 0, 0, w, h)
        val out = ByteArray(n)
        // BT.601 近似:0.299R + 0.587G + 0.114B(桌面版用 ffmpeg format=gray,阈值语义一致)
        for (i in 0 until n) {
            val p = px[i]
            val rr = (p shr 16) and 0xFF
            val gg = (p shr 8) and 0xFF
            val bb = p and 0xFF
            out[i] = ((rr * 299 + gg * 587 + bb * 114) / 1000).toByte()
        }
        if (bmp !== bmpIn) bmp.recycle()
        return out
    }

    // ---------- extractCover ----------

    /// 单帧 JPEG 落盘(封面缓存)。返回写出路径,失败抛异常由通道统一转 error。
    private fun extractCover(path: String, tMs: Long, outPath: String, maxW: Int): String {
        val r = MediaMetadataRetriever()
        try {
            r.setDataSource(path)
            val frame = r.getFrameAtTime(tMs * 1000, MediaMetadataRetriever.OPTION_CLOSEST)
                ?: throw IllegalStateException("抽帧失败:$path@$tMs")
            val scale = maxW.toDouble() / frame.width
            val bmp = if (scale < 1.0) {
                Bitmap.createScaledBitmap(
                    frame,
                    maxW,
                    (frame.height * scale).roundToInt().coerceAtLeast(1),
                    true,
                )
            } else {
                frame
            }
            val f = File(outPath)
            f.parentFile?.mkdirs()
            FileOutputStream(f).use { fos ->
                bmp.compress(Bitmap.CompressFormat.JPEG, 85, fos)
            }
            if (bmp !== frame) bmp.recycle()
            return outPath
        } finally {
            r.release()
        }
    }

    // ---------- cutWindow ----------

    /// 关键帧对齐流复制:起点回退到 ≤startMs 的最近关键帧,视频轨原样拷贝到 outPath。
    /// 返回 {"outPath":.., "snappedMs": 实际起点}。DJI 素材已是 H.264,vivo 配对直接可用。
    private fun cutWindow(path: String, startMs: Long, endMs: Long, outPath: String): Map<String, Any> {
        val ex = MediaExtractor()
        var mux: MediaMuxer? = null
        try {
            ex.setDataSource(path)
            var videoIdx = -1
            var format: MediaFormat? = null
            for (i in 0 until ex.trackCount) {
                val fmt = ex.getTrackFormat(i)
                if (fmt.getString(MediaFormat.KEY_MIME)?.startsWith("video/") == true) {
                    videoIdx = i
                    format = fmt
                    break
                }
            }
            if (videoIdx < 0 || format == null) {
                throw IllegalStateException("没有视频轨:$path")
            }
            ex.selectTrack(videoIdx)

            val f = File(outPath)
            f.parentFile?.mkdirs()
            mux = MediaMuxer(outPath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            val muxTrack = mux.addTrack(format)
            val rotation = if (format.containsKey("rotation-degrees")) {
                format.getInteger("rotation-degrees")
            } else {
                0
            }
            if (rotation != 0) {
                mux.setOrientationHint(rotation)
            }
            mux.start()

            // 起点:回退到最近关键帧(流复制的前提)
            ex.seekTo(startMs * 1000, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            val startUs = ex.sampleTime
            val endUs = endMs * 1000

            val maxBuf = if (format.containsKey(MediaFormat.KEY_MAX_INPUT_SIZE)) {
                format.getInteger(MediaFormat.KEY_MAX_INPUT_SIZE)
            } else {
                1 shl 20
            }
            val buf = ByteBuffer.allocate(maxBuf.coerceAtLeast(1 shl 20))
            val info = MediaCodec.BufferInfo()
            while (true) {
                info.offset = 0
                info.size = ex.readSampleData(buf, 0)
                if (info.size < 0) break
                val t = ex.sampleTime
                if (t > endUs) break
                info.presentationTimeUs = t
                info.flags = ex.sampleFlags
                mux.writeSampleData(muxTrack, buf, info)
                if (!ex.advance()) break
            }
            mux.stop()
            return mapOf("outPath" to outPath, "snappedMs" to startUs / 1000)
        } finally {
            ex.release()
            mux?.release()
        }
    }

    // ---------- writePair ----------

    /// D13 同名配对:JPEG + MP4 写入 MediaStore 指定相对路径(默认 DCIM/ToLive/动图)。
    /// 返回两个 content URI 字符串。
    private fun writePair(
        jpegPath: String,
        mp4Path: String,
        baseName: String,
        rel: String = Environment.DIRECTORY_DCIM + "/ToLive/动图",
    ): List<String> {
        val uris = mutableListOf<String>()
        insertMedia(jpegPath, "$baseName.jpg", "image/jpeg", rel)
            ?.let { uris.add(it.toString()) }
        insertMedia(mp4Path, "$baseName.mp4", "video/mp4", rel)
            ?.let { uris.add(it.toString()) }
        if (uris.size != 2) {
            throw IllegalStateException("MediaStore 写入失败:$baseName")
        }
        return uris
    }

    // ---------- 局域网接收写入(D39)----------

    /// 去重写对:同名同尺寸已存在 → skip(同一成品发过两遍);
    /// 同名不同尺寸 → 加 _N 顺延,不产生覆盖语义混乱。
    ///
    /// 目标目录二选一:[relPath] = MediaStore 相对路径(相册可见);[treeUri] = SAF 授权目录。
    /// SAF 下 DocumentFile 重名由系统自动加后缀,不做 _N 顺延。
    /// 返回 {status: saved|skip, uris?, base?}。
    private fun writePairChecked(
        jpegPath: String,
        mp4Path: String,
        baseName: String,
        relPath: String?,
        treeUri: String?,
    ): Map<String, Any> {
        // SAF 目录直写:不走 MediaStore,相册不一定扫到
        if (!treeUri.isNullOrBlank()) {
            val jpgUri = insertMediaSaf(treeUri, jpegPath, "$baseName.jpg", "image/jpeg")
            val mp4Uri = insertMediaSaf(treeUri, mp4Path, "$baseName.mp4", "video/mp4")
                ?: throw IllegalStateException("SAF 写入失败(MP4):$baseName")
            if (jpgUri == null) throw IllegalStateException("SAF 写入失败(JPG):$baseName")
            return mapOf(
                "status" to "saved",
                "uris" to listOf(jpgUri.toString(), mp4Uri.toString()),
                "base" to baseName,
            )
        }

        val rel = relPath?.ifBlank { null }
            ?: (Environment.DIRECTORY_DCIM + "/ToLive/动图")
        val jpgLen = File(jpegPath).length()
        val mp4Len = File(mp4Path).length()
        if (sizesInRel(rel, "$baseName.jpg").contains(jpgLen) &&
            sizesInRel(rel, "$baseName.mp4").contains(mp4Len)
        ) {
            return mapOf("status" to "skip")
        }
        var base = baseName
        var n = 2
        while (sizesInRel(rel, "$base.jpg").isNotEmpty() || sizesInRel(rel, "$base.mp4").isNotEmpty()) {
            base = "${baseName}_$n"
            n++
            if (n > 99) throw IllegalStateException("同名成品过多,放弃写入:$baseName")
        }
        val uris = writePair(jpegPath, mp4Path, base, rel)
        return mapOf("status" to "saved", "uris" to uris, "base" to base)
    }

    /// SAF 目录下写单个文件:同名先删再建,返回文档 Uri;失败返回 null。
    private fun insertMediaSaf(
        treeUri: String,
        srcPath: String,
        display: String,
        mime: String,
    ): Uri? {
        val tree = DocumentFile.fromTreeUri(this, Uri.parse(treeUri)) ?: return null
        tree.findFile(display)?.delete()
        val doc = tree.createFile(mime, display) ?: return null
        contentResolver.openOutputStream(doc.uri)?.use { os ->
            File(srcPath).inputStream().use { it.copyTo(os) }
        } ?: run { doc.delete(); return null }
        return doc.uri
    }

    /// 该目录下同名行的字节大小列表(动图对跨图片/视频两个集合,都查)
    private fun sizesInRel(relDir: String, display: String): List<Long> {
        val out = mutableListOf<Long>()
        val proj = arrayOf(MediaStore.MediaColumns.SIZE)
        val sel = "${MediaStore.MediaColumns.RELATIVE_PATH}=? AND ${MediaStore.MediaColumns.DISPLAY_NAME}=?"
        val args = arrayOf("$relDir/", display)
        for (u in listOf(
            MediaStore.Video.Media.EXTERNAL_CONTENT_URI,
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
        )) {
            contentResolver.query(u, proj, sel, args, null)?.use { c ->
                while (c.moveToNext()) out.add(c.getLong(0))
            }
        }
        return out
    }

    private fun insertMedia(srcPath: String, display: String, mime: String, relDir: String): Uri? {
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, display)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, relDir)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val uri = if (mime == "image/jpeg") {
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        } else {
            MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        }
        val target = contentResolver.insert(uri, values) ?: return null
        try {
            contentResolver.openOutputStream(target)?.use { os ->
                File(srcPath).inputStream().use { it.copyTo(os) }
            } ?: throw IllegalStateException("打开输出流失败:$display")
            val done = ContentValues().apply {
                put(MediaStore.MediaColumns.IS_PENDING, 0)
            }
            contentResolver.update(target, done, null, null)
            return target
        } catch (e: Exception) {
            contentResolver.delete(target, null, null)
            throw e
        }
    }
}
