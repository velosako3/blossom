// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom.core.platform

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.value
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import platform.CoreFoundation.CFDictionaryAddValue
import platform.CoreFoundation.CFDictionaryCreateMutable
import platform.CoreFoundation.CFMutableDictionaryRef
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFTypeRef
import platform.CoreFoundation.CFTypeRefVar
import platform.CoreFoundation.kCFBooleanTrue
import platform.CoreFoundation.kCFTypeDictionaryKeyCallBacks
import platform.CoreFoundation.kCFTypeDictionaryValueCallBacks
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSData
import platform.Foundation.NSString
import platform.Foundation.NSUTF8StringEncoding
import platform.Foundation.NSUserDefaults
import platform.Foundation.create
import platform.Foundation.dataUsingEncoding
import platform.Network.nw_path_get_status
import platform.Network.nw_path_is_expensive
import platform.Network.nw_path_monitor_create
import platform.Network.nw_path_monitor_set_queue
import platform.Network.nw_path_monitor_set_update_handler
import platform.Network.nw_path_monitor_start
import platform.Network.nw_path_status_satisfied
import platform.Security.SecItemAdd
import platform.Security.SecItemCopyMatching
import platform.Security.SecItemDelete
import platform.Security.errSecSuccess
import platform.Security.kSecAttrAccessible
import platform.Security.kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
import platform.Security.kSecAttrAccount
import platform.Security.kSecAttrService
import platform.Security.kSecClass
import platform.Security.kSecClassGenericPassword
import platform.Security.kSecMatchLimit
import platform.Security.kSecMatchLimitOne
import platform.Security.kSecReturnData
import platform.Security.kSecValueData
import platform.darwin.dispatch_get_main_queue

private const val PREFS_KEY = "blossom.prefs"

/** Preferences in NSUserDefaults (one dictionary, written through on every change). */
fun iosPreferenceStore(): PreferenceStore {
    val defaults = NSUserDefaults.standardUserDefaults
    @Suppress("UNCHECKED_CAST")
    val initial = (defaults.dictionaryForKey(PREFS_KEY) as? Map<Any?, *>).orEmpty()
        .mapNotNull { (k, v) -> (k as? String)?.let { key -> (v as? String)?.let { key to it } } }.toMap()
    return MapPreferenceStore(initial) { defaults.setObject(it, PREFS_KEY) }
}

/**
 * Sessions and tokens in the Keychain (generic passwords, service "blossom", this device only, readable after the
 * first unlock so background sync works). Values an early build kept in NSUserDefaults move over on first read.
 * A build without a signing identity (the unsigned simulator build) has no Keychain access (errSecMissingEntitlement);
 * it falls back to NSUserDefaults so it still works. Installed apps are always signed, so they use the Keychain.
 */
class IosSecureStore : SecureStore {
    private val keychain: Boolean by lazy { query("probe") { SecItemDelete(it) } != ERR_MISSING_ENTITLEMENT }

    override suspend fun get(key: String): String? = if (keychain) read(key) ?: legacy(key) else NSUserDefaults.standardUserDefaults.stringForKey("secure.$key")

    override suspend fun put(key: String, value: String) {
        if (!keychain) return NSUserDefaults.standardUserDefaults.setObject(value, "secure.$key")
        delete(key)
        @Suppress("CAST_NEVER_SUCCEEDS")
        val data = (value as NSString).dataUsingEncoding(NSUTF8StringEncoding) ?: return
        query(key) { d ->
            add(d, kSecValueData, CFBridgingRetain(data))
            CFDictionaryAddValue(d, kSecAttrAccessible, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly)
            SecItemAdd(d, null)
        }
    }

    override suspend fun remove(key: String) {
        if (keychain) delete(key) else NSUserDefaults.standardUserDefaults.removeObjectForKey("secure.$key")
    }

    private fun delete(key: String) { query(key) { SecItemDelete(it) } }

    private fun read(key: String): String? = query(key) { d ->
        CFDictionaryAddValue(d, kSecReturnData, kCFBooleanTrue)
        CFDictionaryAddValue(d, kSecMatchLimit, kSecMatchLimitOne)
        memScoped {
            val out = alloc<CFTypeRefVar>()
            if (SecItemCopyMatching(d, out.ptr) != errSecSuccess) return@memScoped null
            (CFBridgingRelease(out.value) as? NSData)?.let { NSString.create(data = it, encoding = NSUTF8StringEncoding)?.toString() }
        }
    }

    private suspend fun legacy(key: String): String? {
        val defaults = NSUserDefaults.standardUserDefaults
        val old = defaults.stringForKey("secure.$key") ?: return null
        put(key, old)
        defaults.removeObjectForKey("secure.$key")
        return old
    }

    /** A query for [key]'s item; [block] adds to it and runs the Security call. */
    private fun <T> query(key: String, block: (CFMutableDictionaryRef?) -> T): T {
        val d = CFDictionaryCreateMutable(null, 0, kCFTypeDictionaryKeyCallBacks.ptr, kCFTypeDictionaryValueCallBacks.ptr)
        try {
            CFDictionaryAddValue(d, kSecClass, kSecClassGenericPassword)
            add(d, kSecAttrService, CFBridgingRetain("blossom"))
            add(d, kSecAttrAccount, CFBridgingRetain(key))
            return block(d)
        } finally {
            CFRelease(d)
        }
    }

    private companion object { const val ERR_MISSING_ENTITLEMENT = -34018 }

    /** Adds a +1 bridged value; the dictionary keeps its own reference. */
    private fun add(d: CFMutableDictionaryRef?, k: CFTypeRef?, v: CFTypeRef?) {
        CFDictionaryAddValue(d, k, v)
        v?.let { CFRelease(it) }
    }
}

/** Reachability from NWPathMonitor: online when a path is satisfied; metered on cellular / Personal Hotspot. */
class IosNetworkMonitor : NetworkMonitor {
    private val state = MutableStateFlow(NetworkStatus(online = true, metered = false))
    override val status: StateFlow<NetworkStatus> = state
    private val monitor = nw_path_monitor_create()

    init {
        nw_path_monitor_set_update_handler(monitor) { path ->
            state.value = NetworkStatus(online = nw_path_get_status(path) == nw_path_status_satisfied, metered = nw_path_is_expensive(path))
        }
        nw_path_monitor_set_queue(monitor, dispatch_get_main_queue())
        nw_path_monitor_start(monitor)
    }
}
