package ir.hesabix.app

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Bundle
import android.util.Base64
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import ir.hesabix.app.ui.HesabixApp

/**
 * Non-secret UI & white-label connection preferences persisted locally.
 * Never stores passphrases, PINs, or Bearer tokens.
 */
data class UiPreferences(
    val isPersian: Boolean,
    val darkTheme: Boolean,
    val isToman: Boolean,
    val lastSlot: String,
    val serverUrl: String = "",
    val brandName: String = "",
    val brandLogoMime: String = "",
    val brandLogoBase64: String = "",
)

class MainActivity : FragmentActivity() {
    private var isOnline by mutableStateOf(false)
    private var reconnectSignal by mutableIntStateOf(0)
    private var connectivityManager: ConnectivityManager? = null

    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            val wasOffline = !isOnline
            isOnline = true
            if (wasOffline) {
                reconnectSignal += 1
            }
        }

        override fun onLost(network: Network) {
            isOnline = false
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        val vaultDir = filesDir.resolve("hesabix-v2")
        val vaultBaseDir = vaultDir.absolutePath
        val logoFile = vaultDir.resolve(BRAND_LOGO_FILE)
        val cachedLogoB64 = runCatching {
            if (logoFile.isFile && logoFile.length() in 1L..MAX_BRAND_LOGO_BYTES) {
                Base64.encodeToString(logoFile.readBytes(), Base64.NO_WRAP)
            } else {
                ""
            }
        }.getOrDefault("")

        val prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val initialPrefs = UiPreferences(
            isPersian = prefs.getBoolean(KEY_IS_PERSIAN, true),
            darkTheme = prefs.getBoolean(KEY_DARK_THEME, true),
            isToman = prefs.getBoolean(KEY_IS_TOMAN, true),
            lastSlot = prefs.getString(KEY_LAST_SLOT, "default-business") ?: "default-business",
            serverUrl = prefs.getString(KEY_SERVER_URL, "") ?: "",
            brandName = prefs.getString(KEY_BRAND_NAME, "") ?: "",
            brandLogoMime = prefs.getString(KEY_BRAND_LOGO_MIME, "") ?: "",
            brandLogoBase64 = cachedLogoB64,
        )

        val cm = getSystemService(ConnectivityManager::class.java)
        connectivityManager = cm
        isOnline = cm?.activeNetwork
            ?.let { cm.getNetworkCapabilities(it) }
            ?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
        cm?.registerDefaultNetworkCallback(networkCallback)

        setContent {
            HesabixApp(
                vaultBaseDir = vaultBaseDir,
                isOnline = isOnline,
                reconnectSignal = reconnectSignal,
                initialPrefs = initialPrefs,
                onSavePrefs = { updated ->
                    runCatching {
                        if (updated.brandLogoBase64.isBlank()) {
                            if (logoFile.exists()) logoFile.delete()
                        } else {
                            val bytes = Base64.decode(updated.brandLogoBase64, Base64.DEFAULT)
                            if (bytes.size in 1..MAX_BRAND_LOGO_BYTES.toInt()) {
                                vaultDir.mkdirs()
                                logoFile.writeBytes(bytes)
                            }
                        }
                    }
                    prefs.edit()
                        .putBoolean(KEY_IS_PERSIAN, updated.isPersian)
                        .putBoolean(KEY_DARK_THEME, updated.darkTheme)
                        .putBoolean(KEY_IS_TOMAN, updated.isToman)
                        .putString(KEY_LAST_SLOT, updated.lastSlot)
                        .putString(KEY_SERVER_URL, updated.serverUrl)
                        .putString(KEY_BRAND_NAME, updated.brandName)
                        .putString(KEY_BRAND_LOGO_MIME, updated.brandLogoMime)
                        .apply()
                },
                canUseBiometric = ::isBiometricAvailable,
                onAuthenticateBiometric = ::authenticateBiometric,
            )
        }
    }

    private fun isBiometricAvailable(): Boolean {
        val manager = BiometricManager.from(this)
        val result = manager.canAuthenticate(
            BiometricManager.Authenticators.BIOMETRIC_STRONG or
                BiometricManager.Authenticators.BIOMETRIC_WEAK,
        )
        return result == BiometricManager.BIOMETRIC_SUCCESS
    }

    private fun authenticateBiometric(
        title: String,
        subtitle: String,
        negativeText: String,
        onSuccess: () -> Unit,
        onError: (String) -> Unit,
    ) {
        val executor = ContextCompat.getMainExecutor(this)
        val prompt = BiometricPrompt(
            this,
            executor,
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    onSuccess()
                }

                override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                    onError(errString.toString())
                }

                override fun onAuthenticationFailed() {
                    // Wait for retry or cancel.
                }
            },
        )
        val info = BiometricPrompt.PromptInfo.Builder()
            .setTitle(title)
            .setSubtitle(subtitle)
            .setNegativeButtonText(negativeText)
            .build()
        prompt.authenticate(info)
    }

    override fun onDestroy() {
        connectivityManager?.let {
            runCatching { it.unregisterNetworkCallback(networkCallback) }
        }
        super.onDestroy()
    }

    companion object {
        private const val PREFS_NAME = "hesabix_ui_prefs"
        private const val KEY_IS_PERSIAN = "is_persian"
        private const val KEY_DARK_THEME = "dark_theme"
        private const val KEY_IS_TOMAN = "is_toman"
        private const val KEY_LAST_SLOT = "last_slot"
        private const val KEY_SERVER_URL = "custom_server_url"
        private const val KEY_BRAND_NAME = "brand_name"
        private const val KEY_BRAND_LOGO_MIME = "brand_logo_mime"
        private const val BRAND_LOGO_FILE = "brand_logo.bin"
        private const val MAX_BRAND_LOGO_BYTES = 262_144L
    }
}
