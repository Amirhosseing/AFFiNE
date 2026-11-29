package app.affine.pro.host

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Toast
import java.io.File
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Dedicated zero-UI share-sheet trampoline (`@android:style/Theme.Translucent.NoTitleBar`,
 * `excludeFromRecents="true"`, `noHistory="true"`, `taskAffinity=""`).
 *
 * Keeps the temporary `ClipData` / `FLAG_GRANT_READ_URI_PERMISSION` grant alive while copying
 * bounded (`<= 64 MiB`) `content://` stream bytes into `<filesDir>/share-inbox/`, surfaces a
 * visible `Toast` when an incoming share fails completely or partially, routes into the
 * single `MainActivity` task (`singleTask`), and finishes once all queued intents complete
 * so Recents never retains or replays a duplicate AFFiNE task.
 */
class ShareReceiverActivity : Activity() {
  private val mainHandler = Handler(Looper.getMainLooper())
  private val workerExecutor: ExecutorService = Executors.newSingleThreadExecutor()
  private var inFlightTasks = 0

  @Suppress("DEPRECATION")
  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    overridePendingTransition(0, 0)
    if (savedInstanceState != null) {
      finishSilently()
      return
    }
    handleShareIntent(intent)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleShareIntent(intent)
  }

  override fun onDestroy() {
    workerExecutor.shutdown()
    super.onDestroy()
  }

  private fun handleShareIntent(incoming: Intent?) {
    if (
      incoming == null ||
      ShareIntentBridge.isHistoryLaunch(incoming.flags) ||
      !ShareIntentBridge.isShareActionIntent(incoming)
    ) {
      if (inFlightTasks == 0) {
        finishSilently()
      }
      return
    }

    val action = incoming.action ?: run {
      if (inFlightTasks == 0) {
        finishSilently()
      }
      return
    }
    val mimeType = incoming.type ?: "text/plain"
    val subject = incoming.getStringExtra(Intent.EXTRA_SUBJECT) ?: ""
    val text = incoming.getStringExtra(Intent.EXTRA_TEXT)
    val uris = ShareIntentBridge.extractStreamUrisStatic(incoming)
    incoming.action = null

    inFlightTasks += 1
    val appCtx = applicationContext
    val inboxDir = File(filesDir, ShareDiskInbox.DEFAULT_DIR_NAME)
    workerExecutor.execute {
      val resolver = contentResolver
      val streamBytes = ShareIntentBridge.resolveStreamBytesStatic(resolver, uris)
      val streamMimes = LinkedHashMap<String, String>()
      for (uri in uris) {
        val resolvedType = runCatching { resolver.getType(uri) }.getOrNull()
        if (!resolvedType.isNullOrBlank()) {
          streamMimes[uri.toString()] = resolvedType
        }
      }
      val writeResult = ShareDiskInbox(inboxDir).writeBatchWithStats(
        action = action,
        mimeType = mimeType,
        subject = subject,
        text = text,
        streamUris = uris.map { it.toString() },
        streamBytes = streamBytes,
        streamMimeTypes = streamMimes,
      )
      mainHandler.post {
        inFlightTasks = (inFlightTasks - 1).coerceAtLeast(0)
        val batch = writeResult.batch
        if (batch == null) {
          Toast.makeText(
            appCtx,
            "Unable to import shared content (unsupported format or exceeds 64 MB)",
            Toast.LENGTH_SHORT,
          ).show()
          if (inFlightTasks == 0) {
            finishSilently()
          }
          return@post
        }
        if (writeResult.skippedCount > 0) {
          Toast.makeText(
            appCtx,
            "Imported ${batch.items.size} shared item(s); skipped ${writeResult.skippedCount} unsupported or oversized item(s)",
            Toast.LENGTH_SHORT,
          ).show()
        }
        val forward = Intent(this@ShareReceiverActivity, MainActivity::class.java).apply {
          addFlags(
            Intent.FLAG_ACTIVITY_NEW_TASK or
              Intent.FLAG_ACTIVITY_SINGLE_TOP or
              Intent.FLAG_ACTIVITY_CLEAR_TOP,
          )
          putExtra(ShareIntentBridge.EXTRA_FROM_SHARE_RECEIVER, batch.batchId)
        }
        startActivity(forward)
        if (inFlightTasks == 0) {
          finishSilently()
        }
      }
    }
  }

  @Suppress("DEPRECATION")
  private fun finishSilently() {
    if (!isFinishing) {
      finish()
    }
    overridePendingTransition(0, 0)
  }
}
