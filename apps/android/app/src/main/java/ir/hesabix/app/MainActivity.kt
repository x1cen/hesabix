package ir.hesabix.app

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import ir.hesabix.app.ui.HesabixApp
import ir.hesabix.app.ui.theme.HesabixTheme

class MainActivity : ComponentActivity() {
    private var isOnline by mutableStateOf(false)
    private var reconnectSignal by mutableStateOf(0)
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

        val cm = getSystemService(ConnectivityManager::class.java)
        connectivityManager = cm
        isOnline = cm?.activeNetwork
            ?.let { cm.getNetworkCapabilities(it) }
            ?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
        cm?.registerDefaultNetworkCallback(networkCallback)

        val vaultBaseDir = filesDir.resolve("hesabix-v2").absolutePath

        setContent {
            HesabixTheme {
                HesabixApp(
                    vaultBaseDir = vaultBaseDir,
                    isOnline = isOnline,
                    reconnectSignal = reconnectSignal,
                )
            }
        }
    }

    override fun onDestroy() {
        connectivityManager?.let {
            runCatching { it.unregisterNetworkCallback(networkCallback) }
        }
        super.onDestroy()
    }
}
