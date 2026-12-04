package app.affine.pro.host

/**
 * Outcome of the one-shot legacy Android bootstrap sequence.
 */
data class BootstrapOutcome(
  val imported: Boolean,
  val canCreateDefaultWorkspace: Boolean,
  val connectedWorkspaceKeys: List<String>,
  val failedWorkspaceIds: List<String> = emptyList(),
  val preservedLocalWorkspaceRaw: String?,
) {
  val isComplete: Boolean
    get() = imported && failedWorkspaceIds.isEmpty()
}

/**
 * Coordinates the Android startup migration path:
 * `LegacyLocalStorageProbe` -> `nativeImportLegacyLocalStorageProbe` ->
 * mounting allowlisted legacy local workspaces in place via `nativeConnectWorkspace`
 * (zero mounts on empty/corrupt/failed probes so deleted `.db` files never resurrect).
 */
class AndroidBootstrapCoordinator(
  private val handleProvider: () -> Long,
  private val filesDirProvider: () -> String,
) {
  fun start(
    probe: LegacyLocalStorageProbe,
    onComplete: (BootstrapOutcome) -> Unit = {},
  ) {
    probe.capture { raw ->
      onComplete(completeWithProbePayload(raw))
    }
  }

  fun completeWithProbePayload(
    payloadJson: String?,
    allowedKeysCsv: String = "",
  ): BootstrapOutcome {
    val handle = handleProvider()
    if (handle == 0L || payloadJson.isNullOrBlank()) {
      return BootstrapOutcome(
        imported = false,
        canCreateDefaultWorkspace = false,
        connectedWorkspaceKeys = emptyList(),
        failedWorkspaceIds = emptyList(),
        preservedLocalWorkspaceRaw = null,
      )
    }
    val imported = NativeBridge.nativeImportLegacyLocalStorageProbe(
      handle,
      payloadJson,
      allowedKeysCsv,
    )
    if (!imported) {
      return BootstrapOutcome(
        imported = false,
        canCreateDefaultWorkspace = false,
        connectedWorkspaceKeys = emptyList(),
        failedWorkspaceIds = emptyList(),
        preservedLocalWorkspaceRaw = null,
      )
    }

    val canCreateDefault = NativeBridge.nativeCanCreateDefaultWorkspace(handle)
    val preservedRaw = NativeBridge.nativeGetPreservedLocalWorkspaceRaw(handle)
    val allowlistedIds = parseJsonStringArray(
      NativeBridge.nativeGetAllowlistedWorkspaceIdsJson(handle),
    )
    val filesDir = filesDirProvider()
    val connected = mutableListOf<String>()
    val failed = mutableListOf<String>()
    for (workspaceId in allowlistedIds) {
      val key = NativeBridge.nativeConnectWorkspace(handle, filesDir, "local", workspaceId)
      if (key != null) {
        connected.add(key)
      } else {
        failed.add(workspaceId)
      }
    }
    return BootstrapOutcome(
      imported = true,
      canCreateDefaultWorkspace = canCreateDefault,
      connectedWorkspaceKeys = connected,
      failedWorkspaceIds = failed,
      preservedLocalWorkspaceRaw = preservedRaw,
    )
  }

  /**
   * Re-evaluates local workspace mounts against the current allowlist in Rust,
   * dropping obsolete failed IDs removed from the allowlist while preserving
   * already connected healthy workspace handles without reconnecting them.
   */
  fun retryFailedWorkspaces(previous: BootstrapOutcome): BootstrapOutcome {
    if (previous.isComplete || !previous.imported) {
      return previous
    }
    val handle = handleProvider()
    if (handle == 0L) {
      return previous
    }
    val currentAllowlistedIds = parseJsonStringArray(
      NativeBridge.nativeGetAllowlistedWorkspaceIdsJson(handle),
    )
    val filesDir = filesDirProvider()
    val connected = mutableListOf<String>()
    val remainingFailed = mutableListOf<String>()
    for (workspaceId in currentAllowlistedIds) {
      val key = NativeBridge.nativeConnectWorkspace(handle, filesDir, "local", workspaceId)
      if (key != null) {
        if (!connected.contains(key)) {
          connected.add(key)
        }
      } else {
        remainingFailed.add(workspaceId)
      }
    }
    return previous.copy(
      connectedWorkspaceKeys = connected,
      failedWorkspaceIds = remainingFailed,
      preservedLocalWorkspaceRaw = NativeBridge.nativeGetPreservedLocalWorkspaceRaw(handle),
    )
  }

  /**
   * First allowlisted local workspace that `outcome` mounted, which the shell shows in place of
   * the showcase. Returns null before an import or when no allowlisted workspace mounted.
   */
  fun shellWorkspaceId(outcome: BootstrapOutcome): String? {
    val handle = handleProvider()
    if (handle == 0L || !outcome.imported) return null
    return parseJsonStringArray(NativeBridge.nativeGetAllowlistedWorkspaceIdsJson(handle))
      .firstOrNull { it.isNotEmpty() && it !in outcome.failedWorkspaceIds }
  }

  /** What a bootstrap retry runs. */
  enum class Retry {
    /** The workspace is mounted: report the current outcome. */
    NONE,
    /** Read the legacy storage and the allowlist again, then mount. */
    RESTART,
    /** Mount the allowlisted workspaces that failed before. */
    FAILED_WORKSPACES,
  }

  companion object {
    /**
     * Retry for `current`. A complete outcome without a mounted shell workspace (for example an
     * empty allowlist) reads the allowlist again, so a workspace that appears later mounts in
     * the same activity.
     */
    fun retryPlan(current: BootstrapOutcome?, shellWorkspaceMounted: Boolean): Retry = when {
      current == null || !current.imported -> Retry.RESTART
      current.isComplete && shellWorkspaceMounted -> Retry.NONE
      current.isComplete -> Retry.RESTART
      else -> Retry.FAILED_WORKSPACES
    }

    internal fun parseJsonStringArray(rawJson: String): List<String> {
      val len = NativeBridge.nativeJsonStringArrayLen(rawJson)
      if (len <= 0) return emptyList()
      return List(len) { idx ->
        NativeBridge.nativeJsonStringArrayGet(rawJson, idx) ?: ""
      }
    }
  }
}
