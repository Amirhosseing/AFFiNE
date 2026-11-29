package app.affine.pro.host

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.UUID

/**
 * Durable `<filesDir>/share-inbox/` queue written by [ShareReceiverActivity] and drained by
 * [MainActivity] after `AndroidBootstrapCoordinator` mounts local SQLite workspaces.
 *
 * Uses pure `java.io` length-prefixed binary manifests (`AFSH` v1) so both Android ART and
 * standalone JVM parity tests (`kotlin -cp ...:android.jar`) execute identical persistence,
 * quarantine, and SQLite-receipt-gated deletion logic without stubbed `android.*` / `org.json.*` classes.
 */
class ShareDiskInbox(
  private val inboxDir: File,
) {
  companion object {
    const val DEFAULT_DIR_NAME: String = "share-inbox"
    const val INVALID_DIR_NAME: String = "invalid"
    const val MAX_INGEST_ATTEMPTS: Int = 3
    const val MAX_BATCH_ITEMS: Int = 256
    private const val MANIFEST_MAGIC: Int = 0x41465348 // "AFSH"
    private const val MANIFEST_VERSION: Int = 1
  }

  data class PersistedShareItem(
    val id: String,
    val kind: Int,
    val title: String,
    val content: String,
    val mimeType: String,
    val attachmentFileName: String?,
  )

  data class PersistedShareBatch(
    val batchId: String,
    val createdAtMs: Long,
    val items: List<PersistedShareItem>,
  )

  data class WriteBatchResult(
    val batch: PersistedShareBatch?,
    val skippedCount: Int,
  )

  val invalidDir: File
    get() = File(inboxDir, INVALID_DIR_NAME)

  private fun sanitizeId(raw: String): String {
    val sb = StringBuilder(raw.length)
    for (ch in raw) {
      if (ch.isLetterOrDigit() || ch == '-' || ch == '_') {
        sb.append(ch)
      } else {
        sb.append('_')
      }
    }
    return if (sb.isEmpty()) UUID.randomUUID().toString() else sb.toString()
  }

  private fun safeChildFile(fileName: String): File? {
    val trimmed = fileName.trim()
    if (trimmed.isEmpty() || trimmed.contains('/') || trimmed.contains('\\') || trimmed == "." || trimmed == "..") {
      return null
    }
    val candidate = File(inboxDir, trimmed)
    val baseCanon = runCatching { inboxDir.canonicalPath }.getOrNull() ?: return null
    val candCanon = runCatching { candidate.canonicalPath }.getOrNull() ?: return null
    return if (candCanon.startsWith("$baseCanon${File.separator}")) candidate else null
  }

  private fun moveFileIntoDir(src: File, destDir: File) {
    if (!src.isFile) return
    if (!destDir.exists() && !destDir.mkdirs()) return
    val dest = File(destDir, src.name)
    if (!src.renameTo(dest)) {
      runCatching {
        src.copyTo(dest, overwrite = true)
        src.delete()
      }
    }
  }

  private fun quarantineCorruptManifest(manifestFile: File, batchPrefix: String) {
    val targetDir = invalidDir
    val attPrefix = "$batchPrefix-att-"
    inboxDir.listFiles()?.forEach { child ->
      if (child.isFile && child.name.startsWith(attPrefix)) {
        moveFileIntoDir(child, targetDir)
      } else if (child.isFile && child.name == "$batchPrefix.attempts") {
        runCatching { child.delete() }
      }
    }
    moveFileIntoDir(manifestFile, targetDir)
  }

  /** Fast non-blocking check for whether any `.manifest` file is waiting in `<filesDir>/share-inbox/`. */
  fun hasPendingManifests(): Boolean {
    if (!inboxDir.isDirectory) return false
    val names = inboxDir.list() ?: return false
    return names.any { it.endsWith(".manifest") }
  }

  /**
   * Validates and atomically persists one incoming share intent to `<filesDir>/share-inbox/`,
   * returning both the persisted batch (or `null`) and the count of skipped/rejected items.
   */
  fun writeBatchWithStats(
    action: String,
    mimeType: String,
    subject: String,
    text: String?,
    streamUris: List<String>,
    streamBytes: Map<String, ByteArray>,
    streamMimeTypes: Map<String, String> = emptyMap(),
    batchId: String = UUID.randomUUID().toString(),
    createdAtMs: Long = System.currentTimeMillis(),
  ): WriteBatchResult {
    val safeBatchId = sanitizeId(batchId)
    val parsedResult = ShareIntentBridge.buildParsedItemsWithStats(
      action = action,
      mimeType = mimeType,
      subject = subject,
      text = text,
      streamUris = streamUris,
      streamBytes = streamBytes,
      streamMimeTypes = streamMimeTypes,
      idPrefix = safeBatchId,
    )
    val parsed = parsedResult.items
    if (parsed.isEmpty()) {
      return WriteBatchResult(batch = null, skippedCount = parsedResult.skippedCount)
    }
    if (!inboxDir.exists() && !inboxDir.mkdirs()) {
      return WriteBatchResult(batch = null, skippedCount = parsedResult.skippedCount + parsed.size)
    }

    val writtenAttachments = mutableListOf<File>()
    val persistedItems = mutableListOf<PersistedShareItem>()
    try {
      parsed.forEachIndexed { idx, candidate ->
        val attName = if (candidate.bytes != null) {
          val name = "$safeBatchId-att-$idx.bin"
          val dest = safeChildFile(name) ?: throw IllegalStateException("unsafe attachment path")
          val tmp = safeChildFile("$name.tmp") ?: throw IllegalStateException("unsafe temp path")
          FileOutputStream(tmp).use { out ->
            out.write(candidate.bytes)
            out.fd.sync()
          }
          if (!tmp.renameTo(dest)) {
            tmp.copyTo(dest, overwrite = true)
            tmp.delete()
          }
          writtenAttachments.add(dest)
          name
        } else {
          null
        }
        persistedItems.add(
          PersistedShareItem(
            id = candidate.id,
            kind = candidate.kind,
            title = candidate.title,
            content = candidate.content,
            mimeType = candidate.mimeType,
            attachmentFileName = attName,
          ),
        )
      }

      val manifestTmp = safeChildFile("$safeBatchId.manifest.tmp")
        ?: throw IllegalStateException("unsafe manifest tmp")
      val manifestDest = safeChildFile("$safeBatchId.manifest")
        ?: throw IllegalStateException("unsafe manifest dest")
      FileOutputStream(manifestTmp).use { fos ->
        val out = DataOutputStream(fos)
        out.writeInt(MANIFEST_MAGIC)
        out.writeInt(MANIFEST_VERSION)
        out.writeUTF(safeBatchId)
        out.writeLong(createdAtMs)
        out.writeInt(persistedItems.size)
        for (item in persistedItems) {
          out.writeUTF(item.id)
          out.writeInt(item.kind)
          out.writeUTF(item.title)
          out.writeUTF(item.content)
          out.writeUTF(item.mimeType)
          out.writeBoolean(item.attachmentFileName != null)
          if (item.attachmentFileName != null) {
            out.writeUTF(item.attachmentFileName)
          }
        }
        out.flush()
        fos.fd.sync()
      }
      if (!manifestTmp.renameTo(manifestDest)) {
        manifestTmp.copyTo(manifestDest, overwrite = true)
        manifestTmp.delete()
      }
      return WriteBatchResult(
        batch = PersistedShareBatch(
          batchId = safeBatchId,
          createdAtMs = createdAtMs,
          items = persistedItems,
        ),
        skippedCount = parsedResult.skippedCount,
      )
    } catch (_: Throwable) {
      writtenAttachments.forEach { runCatching { it.delete() } }
      safeChildFile("$safeBatchId.manifest.tmp")?.delete()
      safeChildFile("$safeBatchId.manifest")?.delete()
      return WriteBatchResult(batch = null, skippedCount = parsedResult.skippedCount + parsed.size)
    }
  }

  /**
   * Validates and atomically persists one incoming share intent to `<filesDir>/share-inbox/`.
   * Returns `null` without leaving orphan files if zero valid items could be accepted.
   */
  fun writeBatch(
    action: String,
    mimeType: String,
    subject: String,
    text: String?,
    streamUris: List<String>,
    streamBytes: Map<String, ByteArray>,
    streamMimeTypes: Map<String, String> = emptyMap(),
    batchId: String = UUID.randomUUID().toString(),
    createdAtMs: Long = System.currentTimeMillis(),
  ): PersistedShareBatch? = writeBatchWithStats(
    action = action,
    mimeType = mimeType,
    subject = subject,
    text = text,
    streamUris = streamUris,
    streamBytes = streamBytes,
    streamMimeTypes = streamMimeTypes,
    batchId = batchId,
    createdAtMs = createdAtMs,
  ).batch

  /** Lists pending persisted batches in deterministic `(createdAtMs, batchId)` FIFO order. */
  fun listPendingBatches(): List<PersistedShareBatch> {
    val files = inboxDir.listFiles { f -> f.isFile && f.name.endsWith(".manifest") } ?: return emptyList()
    val batches = mutableListOf<PersistedShareBatch>()
    for (file in files) {
      val decoded = runCatching {
        DataInputStream(FileInputStream(file)).use { input ->
          val magic = input.readInt()
          val version = input.readInt()
          if (magic != MANIFEST_MAGIC || version != MANIFEST_VERSION) {
            return@use null
          }
          val batchId = input.readUTF()
          val createdAtMs = input.readLong()
          val count = input.readInt()
          if (count <= 0 || count > MAX_BATCH_ITEMS) {
            return@use null
          }
          val items = ArrayList<PersistedShareItem>(count)
          repeat(count) {
            val id = input.readUTF()
            val kind = input.readInt()
            val title = input.readUTF()
            val content = input.readUTF()
            val mimeType = input.readUTF()
            val hasAtt = input.readBoolean()
            val attName = if (hasAtt) input.readUTF() else null
            items.add(
              PersistedShareItem(
                id = id,
                kind = kind,
                title = title,
                content = content,
                mimeType = mimeType,
                attachmentFileName = attName,
              ),
            )
          }
          PersistedShareBatch(batchId = batchId, createdAtMs = createdAtMs, items = items)
        }
      }.getOrNull()
      if (decoded == null) {
        val batchPrefix = file.name.removeSuffix(".manifest")
        quarantineCorruptManifest(file, batchPrefix)
      } else {
        batches.add(decoded)
      }
    }
    batches.sortWith(compareBy<PersistedShareBatch> { it.createdAtMs }.thenBy { it.batchId })
    return batches
  }

  fun readAttachmentBytes(item: PersistedShareItem): ByteArray? {
    val name = item.attachmentFileName ?: return null
    val file = safeChildFile(name) ?: return null
    if (!file.isFile) return null
    val len = file.length()
    if (len <= 0L || len > ShareIntentBridge.MAX_ATTACHMENT_BYTES.toLong()) return null
    return runCatching { file.readBytes() }.getOrNull()
  }

  fun incrementAttempts(batchId: String): Int {
    val file = safeChildFile("$batchId.attempts") ?: return MAX_INGEST_ATTEMPTS
    val prev = runCatching {
      if (file.isFile) file.readText().trim().toIntOrNull() ?: 0 else 0
    }.getOrDefault(0)
    val next = prev + 1
    runCatching { file.writeText(next.toString()) }
    return next
  }

  fun clearAttempts(batchId: String) {
    safeChildFile("$batchId.attempts")?.delete()
  }

  fun quarantineBatch(batch: PersistedShareBatch) {
    val targetDir = invalidDir
    for (item in batch.items) {
      val name = item.attachmentFileName ?: continue
      safeChildFile(name)?.let { moveFileIntoDir(it, targetDir) }
    }
    safeChildFile("${batch.batchId}.manifest")?.let { moveFileIntoDir(it, targetDir) }
    clearAttempts(batch.batchId)
  }

  fun removeCommittedBatch(batch: PersistedShareBatch) {
    for (item in batch.items) {
      val name = item.attachmentFileName ?: continue
      safeChildFile(name)?.delete()
    }
    safeChildFile("${batch.batchId}.manifest")?.delete()
    clearAttempts(batch.batchId)
  }
}

/**
 * Zero-JNA / zero-UniFFI Android `ACTION_SEND` / `ACTION_SEND_MULTIPLE` narrow bridge.
 * Extracts shared URLs, plain text, images, or PDFs (`<= 64 MiB` bounded `content://` streams),
 * drains durable `<filesDir>/share-inbox/` batches in strict FIFO order with single-flight
 * re-drain coalescing, quarantines permanently corrupt or repeatedly failing batches into
 * `invalid/`, and deletes persisted manifests ONLY after SQLite confirms durable receipt
 * (`nativeShareIsDurablyCommitted`).
 */
class ShareIntentBridge(
  private val handleProvider: () -> Long,
) {
  companion object {
    const val KIND_URL: Int = 0
    const val KIND_TEXT: Int = 1
    const val KIND_IMAGE: Int = 2
    const val KIND_PDF: Int = 3
    const val MAX_ATTACHMENT_BYTES: Int = 64 * 1024 * 1024
    const val MAX_BATCH_ITEMS: Int = ShareDiskInbox.MAX_BATCH_ITEMS
    const val EXTRA_FROM_SHARE_RECEIVER: String = "app.affine.pro.host.EXTRA_FROM_SHARE_RECEIVER"
    private const val HISTORY_LAUNCH_FLAG: Int = 0x00100000 // Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY

    fun isHistoryLaunch(flags: Int): Boolean = (flags and HISTORY_LAUNCH_FLAG) != 0

    fun isShareActionIntent(candidate: Intent?): Boolean {
      val action = candidate?.action ?: return false
      return action == Intent.ACTION_SEND || action == Intent.ACTION_SEND_MULTIPLE
    }

    /**
     * Classifies a shared stream attachment into `KIND_IMAGE` or `KIND_PDF`, failing closed (`null`)
     * on unsupported binary MIME types.
     */
    fun classifyAttachmentKind(mimeType: String?, uriString: String): Int? {
      val cleanMime = mimeType?.trim()?.lowercase() ?: ""
      val cleanUri = uriString.trim().lowercase()
      if (
        cleanMime == "application/pdf" ||
        ((cleanMime.isEmpty() || cleanMime == "*/*" || cleanMime == "application/octet-stream") &&
          cleanUri.endsWith(".pdf"))
      ) {
        return KIND_PDF
      }
      if (
        cleanMime.startsWith("image/") ||
        ((cleanMime.isEmpty() || cleanMime == "*/*") &&
          (cleanUri.endsWith(".png") ||
            cleanUri.endsWith(".jpg") ||
            cleanUri.endsWith(".jpeg") ||
            cleanUri.endsWith(".webp") ||
            cleanUri.endsWith(".gif")))
      ) {
        return KIND_IMAGE
      }
      return null
    }

    data class ParsedShareCandidate(
      val id: String,
      val kind: Int,
      val title: String,
      val content: String,
      val mimeType: String,
      val bytes: ByteArray?,
    )

    data class ParseShareResult(
      val items: List<ParsedShareCandidate>,
      val skippedCount: Int,
    )

    /**
     * Pure-Kotlin validator building canonical share candidates and skipped item count for
     * both `ShareDiskInbox` and direct `enqueueParsedPayloads`.
     */
    fun buildParsedItemsWithStats(
      action: String,
      mimeType: String,
      subject: String,
      text: String?,
      streamUris: List<String>,
      streamBytes: Map<String, ByteArray>,
      streamMimeTypes: Map<String, String> = emptyMap(),
      idPrefix: String,
    ): ParseShareResult {
      val out = mutableListOf<ParsedShareCandidate>()
      var skipped = 0
      var remainingBudget = MAX_ATTACHMENT_BYTES
      if (action == "android.intent.action.SEND") {
        if (!text.isNullOrBlank()) {
          val trimmed = text.trim()
          val kind = if (trimmed.startsWith("https://") || trimmed.startsWith("http://")) {
            KIND_URL
          } else {
            KIND_TEXT
          }
          out.add(
            ParsedShareCandidate(
              id = "$idPrefix-0",
              kind = kind,
              title = subject,
              content = trimmed,
              mimeType = "text/plain",
              bytes = null,
            ),
          )
        }
        streamUris.forEachIndexed { idx, uriString ->
          if (out.size >= MAX_BATCH_ITEMS) {
            skipped += 1
            return@forEachIndexed
          }
          val trimmedUri = uriString.trim()
          if (
            !(trimmedUri.startsWith("content://") ||
              trimmedUri.startsWith("https://") ||
              trimmedUri.startsWith("http://"))
          ) {
            skipped += 1
            return@forEachIndexed
          }
          val bytes = streamBytes[uriString]
          if (bytes == null || bytes.isEmpty() || bytes.size > remainingBudget) {
            skipped += 1
            return@forEachIndexed
          }
          val effectiveMime = streamMimeTypes[uriString]?.takeIf { it.isNotBlank() } ?: mimeType
          val attKind = classifyAttachmentKind(effectiveMime, trimmedUri)
          if (attKind == null) {
            skipped += 1
            return@forEachIndexed
          }
          val itemSuffix = if (attKind == KIND_PDF) "pdf" else "img"
          remainingBudget -= bytes.size
          out.add(
            ParsedShareCandidate(
              id = "$idPrefix-$itemSuffix-$idx",
              kind = attKind,
              title = subject,
              content = trimmedUri,
              mimeType = if (attKind == KIND_PDF && !effectiveMime.lowercase().contains("pdf")) {
                "application/pdf"
              } else {
                effectiveMime
              },
              bytes = bytes,
            ),
          )
        }
      } else if (action == "android.intent.action.SEND_MULTIPLE") {
        streamUris.forEachIndexed { idx, uriString ->
          if (out.size >= MAX_BATCH_ITEMS) {
            skipped += 1
            return@forEachIndexed
          }
          val trimmedUri = uriString.trim()
          if (
            !(trimmedUri.startsWith("content://") ||
              trimmedUri.startsWith("https://") ||
              trimmedUri.startsWith("http://"))
          ) {
            skipped += 1
            return@forEachIndexed
          }
          val bytes = streamBytes[uriString]
          if (bytes == null || bytes.isEmpty() || bytes.size > remainingBudget) {
            skipped += 1
            return@forEachIndexed
          }
          val effectiveMime = streamMimeTypes[uriString]?.takeIf { it.isNotBlank() } ?: mimeType
          val attKind = classifyAttachmentKind(effectiveMime, trimmedUri)
          if (attKind == null) {
            skipped += 1
            return@forEachIndexed
          }
          remainingBudget -= bytes.size
          out.add(
            ParsedShareCandidate(
              id = "$idPrefix-multi-$idx",
              kind = attKind,
              title = subject,
              content = trimmedUri,
              mimeType = if (attKind == KIND_PDF && !effectiveMime.lowercase().contains("pdf")) {
                "application/pdf"
              } else {
                effectiveMime
              },
              bytes = bytes,
            ),
          )
        }
      }
      return ParseShareResult(items = out, skippedCount = skipped)
    }

    fun buildParsedItems(
      action: String,
      mimeType: String,
      subject: String,
      text: String?,
      streamUris: List<String>,
      streamBytes: Map<String, ByteArray>,
      streamMimeTypes: Map<String, String> = emptyMap(),
      idPrefix: String,
    ): List<ParsedShareCandidate> = buildParsedItemsWithStats(
      action = action,
      mimeType = mimeType,
      subject = subject,
      text = text,
      streamUris = streamUris,
      streamBytes = streamBytes,
      streamMimeTypes = streamMimeTypes,
      idPrefix = idPrefix,
    ).items

    /**
     * Reads up to `MAX_ATTACHMENT_BYTES` from a `content://` URI via `ContentResolver`.
     * Rejects `file://` or other schemes, unreadable/empty streams, and payloads exceeding 64 MiB.
     */
    fun readContentUriBounded(
      resolver: ContentResolver,
      uri: Uri,
      remainingBudgetBytes: Int = MAX_ATTACHMENT_BYTES,
    ): ByteArray? {
      val scheme = uri.scheme?.lowercase() ?: return null
      if (scheme != "content") return null
      val cap = remainingBudgetBytes.coerceIn(0, MAX_ATTACHMENT_BYTES)
      if (cap <= 0) return null
      return runCatching {
        resolver.openInputStream(uri)?.use { input ->
          val out = ByteArrayOutputStream()
          val buf = ByteArray(64 * 1024)
          var total = 0
          while (true) {
            val n = input.read(buf)
            if (n < 0) break
            if (n == 0) continue
            if (total + n > cap) {
              return null
            }
            out.write(buf, 0, n)
            total += n
          }
          if (total <= 0) null else out.toByteArray()
        }
      }.getOrNull()
    }

    fun extractStreamUrisStatic(intent: Intent?): List<Uri> {
      if (intent == null) return emptyList()
      val out = mutableListOf<Uri>()
      if (intent.action == Intent.ACTION_SEND) {
        @Suppress("DEPRECATION")
        val single = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
        if (single != null) out.add(single)
      } else if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
        @Suppress("DEPRECATION")
        val multi = intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM) ?: emptyList()
        out.addAll(multi)
      }
      return out
    }

    fun resolveStreamBytesStatic(resolver: ContentResolver, uris: List<Uri>): Map<String, ByteArray> {
      if (uris.isEmpty()) return emptyMap()
      val resolved = LinkedHashMap<String, ByteArray>()
      var remaining = MAX_ATTACHMENT_BYTES
      for (uri in uris) {
        if (resolved.size >= MAX_BATCH_ITEMS) break
        val key = uri.toString()
        if (resolved.containsKey(key)) continue
        val bytes = readContentUriBounded(resolver, uri, remaining) ?: continue
        resolved[key] = bytes
        remaining -= bytes.size
        if (remaining <= 0) break
      }
      return resolved
    }

    /**
     * Maps `(bootstrapCompleted, outcome)` onto the canonical [ShareDrainTarget] contract:
     * - Pre-bootstrap, failed probe (`!outcome.imported`), or any failed local workspace mount
     *   (`outcome.failedWorkspaceIds.isNotEmpty()`) -> [ShareDrainTarget.PendingBootstrap]
     *   (retains manifests & attachments on disk until workspace recovery succeeds);
     * - Healthy bootstrap with a mounted local workspace -> [ShareDrainTarget.DurableWorkspace];
     * - Healthy bootstrap with zero local workspaces -> [ShareDrainTarget.EphemeralStandalone].
     */
    fun resolveDrainTarget(
      bootstrapCompleted: Boolean,
      outcome: BootstrapOutcome?,
    ): ShareDrainTarget {
      if (!bootstrapCompleted || outcome == null || !outcome.isComplete) {
        return ShareDrainTarget.PendingBootstrap
      }
      val wsKey = outcome.connectedWorkspaceKeys.firstOrNull()?.trim().orEmpty()
      return when {
        wsKey.isNotEmpty() -> ShareDrainTarget.DurableWorkspace(wsKey)
        outcome.canCreateDefaultWorkspace -> ShareDrainTarget.EphemeralStandalone
        else -> ShareDrainTarget.PendingBootstrap
      }
    }
  }

  /**
   * Explicit 3-state target contract for `<filesDir>/share-inbox/` draining so pre-bootstrap
   * retention, ephemeral standalone delivery, and SQLite receipt-gated workspace persistence
   * never conflate an empty string.
   */
  sealed interface ShareDrainTarget {
    /** Bootstrap has not yet settled; keep disk batches intact without delivering into demo doc. */
    data object PendingBootstrap : ShareDrainTarget

    /** Bootstrap settled with no mounted SQLite workspace (standalone in-memory mode);
     *  delete each disk batch once all items are consumed into the live session so cold starts
     *  never replay already-delivered shares. */
    data object EphemeralStandalone : ShareDrainTarget

    /** Bootstrap settled with a mounted SQLite workspace (`storageKey`);
     *  delete each disk batch ONLY after `nativeShareIsDurablyCommitted` confirms SQLite receipt. */
    data class DurableWorkspace(val storageKey: String) : ShareDrainTarget
  }

  /** Immutable snapshot of one incoming system share intent staged in the FIFO queue. */
  data class PendingShareDescriptor(
    val action: String,
    val mimeType: String,
    val subject: String,
    val text: String?,
    val streamUris: List<String>,
    val rawUris: List<Uri>,
    val idPrefix: String? = null,
    val streamMimeTypes: Map<String, String> = emptyMap(),
  )

  private var autoBatchSeq: Long = 0L
  private val pendingQueue: ArrayDeque<PendingShareDescriptor> = ArrayDeque()
  private var resolveInFlight: Boolean = false

  private val drainLock = Any()
  private var diskDrainInFlight: Boolean = false
  private var diskDrainPending: Boolean = false

  private fun nextDefaultPrefix(): String {
    autoBatchSeq += 1L
    return "share-${System.nanoTime()}-$autoBatchSeq"
  }

  fun stageDescriptor(descriptor: PendingShareDescriptor) {
    pendingQueue.addLast(descriptor)
  }

  fun stagedIntentCount(): Int = pendingQueue.size

  fun isResolveInFlight(): Boolean = resolveInFlight

  fun isItemConsumed(id: String): Boolean {
    val handle = handleProvider()
    if (handle == 0L) return false
    return NativeBridge.nativeShareIsConsumed(handle, id)
  }

  /**
   * Single authoritative disk-inbox drainer shared by [MainActivity] (via [triggerDiskInboxDrainAsync])
   * and JVM parity tests (directly via [drainDiskInbox]).
   */
  private fun drainDiskInboxPass(
    inbox: ShareDiskInbox,
    drainTargetProvider: () -> ShareDrainTarget,
    isReady: () -> Boolean,
    ingestNative: () -> Int,
    onBatchQuarantined: (String) -> Unit,
    runNative: (() -> Unit) -> Unit,
  ): Int {
    var totalCommitted = 0
    val batches = inbox.listPendingBatches()
    for (batch in batches) {
      val bytesByItemId = LinkedHashMap<String, ByteArray>()
      var missingAttachment = false
      for (item in batch.items) {
        if (item.attachmentFileName != null) {
          val bytes = inbox.readAttachmentBytes(item)
          if (bytes == null) {
            missingAttachment = true
            break
          }
          bytesByItemId[item.id] = bytes
        }
      }
      if (missingAttachment) {
        inbox.quarantineBatch(batch)
        onBatchQuarantined(batch.batchId)
        continue
      }

      var shouldRemoveBatch = false
      var mountedWorkspaceAttempted = false
      var batchCommittedCount = 0
      var readyForBatch = false

      runNative {
        val handle = handleProvider()
        if (handle == 0L || !isReady()) {
          return@runNative
        }
        val target = drainTargetProvider()
        if (target is ShareDrainTarget.PendingBootstrap) {
          return@runNative
        }
        val durableWsKey = (target as? ShareDrainTarget.DurableWorkspace)?.storageKey?.trim().orEmpty()
        if (target is ShareDrainTarget.DurableWorkspace && durableWsKey.isEmpty()) {
          return@runNative
        }
        readyForBatch = true
        val isDurableWorkspace = target is ShareDrainTarget.DurableWorkspace
        mountedWorkspaceAttempted = isDurableWorkspace
        var needsIngest = false

        for (item in batch.items) {
          if (isDurableWorkspace && NativeBridge.nativeShareIsDurablyCommitted(handle, durableWsKey, item.id)) {
            continue
          }
          if (!isDurableWorkspace && NativeBridge.nativeShareIsConsumed(handle, item.id)) {
            continue
          }
          val ok = if (item.attachmentFileName != null) {
            val bytes = bytesByItemId[item.id] ?: continue
            NativeBridge.nativeShareEnqueueBytes(
              handle,
              item.id,
              item.kind,
              item.title,
              item.content,
              item.mimeType,
              bytes,
            )
          } else {
            NativeBridge.nativeShareEnqueue(
              handle,
              item.id,
              item.kind,
              item.title,
              item.content,
              item.mimeType,
            )
          }
          if (ok || NativeBridge.nativeSharePendingCount(handle) > 0) {
            needsIngest = true
          }
        }

        if (needsIngest || NativeBridge.nativeSharePendingCount(handle) > 0) {
          batchCommittedCount = ingestNative()
        }

        shouldRemoveBatch = if (isDurableWorkspace) {
          batch.items.all { item ->
            NativeBridge.nativeShareIsDurablyCommitted(handle, durableWsKey, item.id)
          }
        } else {
          batch.items.all { item ->
            NativeBridge.nativeShareIsConsumed(handle, item.id)
          }
        }
      }

      totalCommitted += batchCommittedCount
      if (!readyForBatch) {
        break
      }
      if (shouldRemoveBatch) {
        inbox.removeCommittedBatch(batch)
      } else if (mountedWorkspaceAttempted) {
        val attempts = inbox.incrementAttempts(batch.batchId)
        if (attempts >= ShareDiskInbox.MAX_INGEST_ATTEMPTS) {
          inbox.quarantineBatch(batch)
          onBatchQuarantined(batch.batchId)
        }
      }
    }
    return totalCommitted
  }

  /**
   * Synchronously drains `<filesDir>/share-inbox/` using single-flight coalescing under [ShareDrainTarget].
   */
  fun drainDiskInbox(
    inbox: ShareDiskInbox,
    drainTargetProvider: () -> ShareDrainTarget = { ShareDrainTarget.EphemeralStandalone },
    isReady: () -> Boolean,
    ingestNative: () -> Int,
    onBatchQuarantined: (String) -> Unit = {},
    runNative: (() -> Unit) -> Unit = { it() },
  ): Int {
    if (!inbox.hasPendingManifests() || !isReady() || handleProvider() == 0L) {
      return 0
    }
    synchronized(drainLock) {
      if (diskDrainInFlight) {
        diskDrainPending = true
        return 0
      }
      diskDrainInFlight = true
      diskDrainPending = false
    }
    var total = 0
    try {
      while (true) {
        total += drainDiskInboxPass(
          inbox = inbox,
          drainTargetProvider = drainTargetProvider,
          isReady = isReady,
          ingestNative = ingestNative,
          onBatchQuarantined = onBatchQuarantined,
          runNative = runNative,
        )
        val shouldRepeat = synchronized(drainLock) {
          if (diskDrainPending && inbox.hasPendingManifests()) {
            diskDrainPending = false
            true
          } else {
            diskDrainPending = false
            diskDrainInFlight = false
            false
          }
        }
        if (!shouldRepeat) break
      }
      return total
    } catch (t: Throwable) {
      synchronized(drainLock) {
        diskDrainPending = false
        diskDrainInFlight = false
      }
      throw t
    }
  }

  /**
   * Asynchronous single-flight disk-inbox trigger used by [MainActivity].
   * Performs a fast non-blocking manifest check before spawning any worker thread and coalesces
   * concurrent `onNewIntent` / `onResume` triggers via `diskDrainPending`.
   */
  fun triggerDiskInboxDrainAsync(
    inbox: ShareDiskInbox,
    drainTargetProvider: () -> ShareDrainTarget,
    isReady: () -> Boolean,
    ingestNative: () -> Int,
    runNative: (() -> Unit) -> Unit,
    onBatchQuarantined: (String) -> Unit = {},
  ) {
    if (!inbox.hasPendingManifests() || !isReady() || handleProvider() == 0L) {
      return
    }
    synchronized(drainLock) {
      if (diskDrainInFlight) {
        diskDrainPending = true
        return
      }
      diskDrainInFlight = true
      diskDrainPending = false
    }
    Thread {
      try {
        while (true) {
          drainDiskInboxPass(
            inbox = inbox,
            drainTargetProvider = drainTargetProvider,
            isReady = isReady,
            ingestNative = ingestNative,
            onBatchQuarantined = onBatchQuarantined,
            runNative = runNative,
          )
          val shouldRepeat = synchronized(drainLock) {
            if (diskDrainPending && inbox.hasPendingManifests()) {
              diskDrainPending = false
              true
            } else {
              diskDrainPending = false
              diskDrainInFlight = false
              false
            }
          }
          if (!shouldRepeat) break
        }
      } catch (_: Throwable) {
        synchronized(drainLock) {
          diskDrainPending = false
          diskDrainInFlight = false
        }
      }
    }.start()
  }

  fun drainStagedQueue(
    isReady: () -> Boolean,
    resolveStreamAsync: (PendingShareDescriptor, (Map<String, ByteArray>) -> Unit) -> Unit,
    ingestNative: () -> Int,
  ) {
    if (!isReady() || resolveInFlight || handleProvider() == 0L) {
      return
    }
    while (true) {
      val next = pendingQueue.removeFirstOrNull()
      if (next == null) {
        if (pendingCount() > 0) {
          ingestNative()
        }
        return
      }
      if (next.streamUris.isEmpty()) {
        enqueueParsedPayloads(
          action = next.action,
          mimeType = next.mimeType,
          subject = next.subject,
          text = next.text,
          streamUris = emptyList(),
          streamBytes = emptyMap(),
          streamMimeTypes = next.streamMimeTypes,
          idPrefix = next.idPrefix,
        )
        ingestNative()
        continue
      }
      resolveInFlight = true
      resolveStreamAsync(next) { resolvedBytes ->
        resolveInFlight = false
        if (handleProvider() != 0L) {
          enqueueParsedPayloads(
            action = next.action,
            mimeType = next.mimeType,
            subject = next.subject,
            text = next.text,
            streamUris = next.streamUris,
            streamBytes = resolvedBytes,
            streamMimeTypes = next.streamMimeTypes,
            idPrefix = next.idPrefix,
          )
          if (isReady()) {
            ingestNative()
          }
          drainStagedQueue(
            isReady = isReady,
            resolveStreamAsync = resolveStreamAsync,
            ingestNative = ingestNative,
          )
        }
      }
      return
    }
  }

  fun extractStreamUris(intent: Intent?): List<Uri> = extractStreamUrisStatic(intent)

  fun resolveStreamBytes(resolver: ContentResolver, uris: List<Uri>): Map<String, ByteArray> =
    resolveStreamBytesStatic(resolver, uris)

  fun enqueueParsedPayloads(
    action: String,
    mimeType: String,
    subject: String,
    text: String?,
    streamUris: List<String>,
    streamBytes: Map<String, ByteArray> = emptyMap(),
    streamMimeTypes: Map<String, String> = emptyMap(),
    idPrefix: String? = null,
  ): Int {
    val handle = handleProvider()
    if (handle == 0L) return 0
    val effectivePrefix = idPrefix ?: nextDefaultPrefix()
    val candidates = buildParsedItems(
      action = action,
      mimeType = mimeType,
      subject = subject,
      text = text,
      streamUris = streamUris,
      streamBytes = streamBytes,
      streamMimeTypes = streamMimeTypes,
      idPrefix = effectivePrefix,
    )
    var accepted = 0
    for (item in candidates) {
      val ok = if (item.bytes != null) {
        NativeBridge.nativeShareEnqueueBytes(
          handle,
          item.id,
          item.kind,
          item.title,
          item.content,
          item.mimeType,
          item.bytes,
        )
      } else {
        NativeBridge.nativeShareEnqueue(
          handle,
          item.id,
          item.kind,
          item.title,
          item.content,
          item.mimeType,
        )
      }
      if (ok) {
        accepted += 1
      }
    }
    return accepted
  }

  fun pendingCount(): Int {
    val handle = handleProvider()
    if (handle == 0L) return 0
    return NativeBridge.nativeSharePendingCount(handle)
  }

  fun drainJson(): String {
    val handle = handleProvider()
    if (handle == 0L) return "[]"
    return NativeBridge.nativeShareDrainJson(handle) ?: "[]"
  }
}
