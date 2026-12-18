package ir.hesabix.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountBalance
import androidx.compose.material.icons.filled.Dashboard
import androidx.compose.material.icons.filled.Inventory2
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.PointOfSale
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.DashboardSnapshot
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.ui.screens.AuthVaultScreen
import ir.hesabix.app.ui.screens.CatalogScreen
import ir.hesabix.app.ui.screens.DashboardScreen
import ir.hesabix.app.ui.screens.LedgerSyncScreen
import ir.hesabix.app.ui.screens.PosInvoiceScreen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HesabixApp(
    vaultBaseDir: String,
    isOnline: Boolean,
    reconnectSignal: Int,
) {
    var isPersian by remember { mutableStateOf(true) }
    var selectedTab by remember { mutableIntStateOf(4) }
    var snapshot by remember { mutableStateOf<DashboardSnapshot?>(null) }
    var serverUrl by remember { mutableStateOf("https://sync.hesabix.ir") }
    var accessToken by remember { mutableStateOf("") }
    var pinUnlockInput by remember { mutableStateOf("") }
    var pinError by remember { mutableStateOf<String?>(null) }
    var isSyncing by remember { mutableStateOf(false) }

    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    fun t(fa: String, en: String): String = if (isPersian) fa else en

    fun refreshDashboard() {
        scope.launch {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.dashboard() }
            if (res is BridgeResult.Ok) {
                snapshot = res.data
            }
        }
    }

    fun runSyncNow() {
        if (snapshot == null || isSyncing || serverUrl.isBlank() || accessToken.isBlank()) return
        isSyncing = true
        scope.launch {
            val res = withContext(Dispatchers.IO) {
                HesabixNativeBridge.triggerSync(serverUrl, accessToken)
            }
            isSyncing = false
            when (res) {
                is BridgeResult.Ok -> {
                    val s = res.data
                    snackbarHostState.showSnackbar(
                        t(
                            "همگام‌سازی انجام شد: ارسال=${s.pushedOk} دریافت=${s.pulled} تعارض=${s.conflicted}",
                            "Synced: pushed=${s.pushedOk} pulled=${s.pulled} conflicts=${s.conflicted}",
                        ),
                    )
                    refreshDashboard()
                }
                is BridgeResult.Err -> snackbarHostState.showSnackbar(res.message)
            }
        }
    }

    // Automatic sync when connectivity returns after offline period.
    LaunchedEffect(reconnectSignal) {
        if (reconnectSignal > 0 && isOnline && snapshot != null && accessToken.isNotBlank()) {
            runSyncNow()
        }
    }

    CompositionLocalProvider(
        LocalLayoutDirection provides if (isPersian) LayoutDirection.Rtl else LayoutDirection.Ltr,
    ) {
        val current = snapshot
        if (current != null && current.pinLocked && current.pinSet) {
            Surface(modifier = Modifier.fillMaxSize()) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(24.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = t("حسابیکس — قفل امنیتی", "Hesabix — PIN Lock"),
                        style = MaterialTheme.typography.headlineSmall,
                    )
                    OutlinedTextField(
                        value = pinUnlockInput,
                        onValueChange = { pinUnlockInput = it },
                        label = { Text(t("رمز محلی Argon2id", "Argon2id PIN")) },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    pinError?.let {
                        Text(text = it, color = MaterialTheme.colorScheme.error)
                    }
                    Button(
                        onClick = {
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.verifyPin(pinUnlockInput)
                                }
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        pinUnlockInput = ""
                                        pinError = null
                                        refreshDashboard()
                                    }
                                    is BridgeResult.Err -> pinError = res.message
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(t("باز کردن قفل", "Unlock"))
                    }
                }
            }
            return@CompositionLocalProvider
        }

        Scaffold(
            snackbarHost = { SnackbarHost(snackbarHostState) },
            topBar = {
                TopAppBar(
                    title = {
                        Column {
                            Text(
                                text = t("حسابیکس", "Hesabix"),
                                style = MaterialTheme.typography.titleMedium,
                            )
                            val netLabel = when {
                                isSyncing -> t("در حال همگام‌سازی…", "Syncing…")
                                isOnline -> t("آنلاین", "Online")
                                else -> t("آفلاین — ذخیره در SQLCipher", "Offline — SQLCipher")
                            }
                            val pending = current?.pendingOps ?: 0
                            Text(
                                text = "$netLabel (${pending})",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.primary,
                            )
                        }
                    },
                    actions = {
                        TextButton(onClick = { isPersian = !isPersian }) {
                            Text(if (isPersian) "EN" else "فا")
                        }
                        IconButton(onClick = { runSyncNow() }) {
                            Icon(
                                imageVector = Icons.Filled.Sync,
                                contentDescription = t("همگام‌سازی", "Sync"),
                            )
                        }
                    },
                )
            },
            bottomBar = {
                NavigationBar {
                    NavigationBarItem(
                        selected = selectedTab == 0,
                        onClick = { selectedTab = 0 },
                        icon = { Icon(Icons.Filled.Dashboard, contentDescription = null) },
                        label = { Text(t("داشبورد", "Home")) },
                    )
                    NavigationBarItem(
                        selected = selectedTab == 1,
                        onClick = { selectedTab = 1 },
                        icon = { Icon(Icons.Filled.Inventory2, contentDescription = null) },
                        label = { Text(t("کاتالوگ", "Catalog")) },
                    )
                    NavigationBarItem(
                        selected = selectedTab == 2,
                        onClick = { selectedTab = 2 },
                        icon = { Icon(Icons.Filled.PointOfSale, contentDescription = null) },
                        label = { Text(t("فروش", "POS")) },
                    )
                    NavigationBarItem(
                        selected = selectedTab == 3,
                        onClick = { selectedTab = 3 },
                        icon = { Icon(Icons.Filled.AccountBalance, contentDescription = null) },
                        label = { Text(t("دفتر", "Ledger")) },
                    )
                    NavigationBarItem(
                        selected = selectedTab == 4,
                        onClick = { selectedTab = 4 },
                        icon = { Icon(Icons.Filled.Lock, contentDescription = null) },
                        label = { Text(t("خزانه", "Vault")) },
                    )
                }
            },
        ) { innerPadding ->
            Row(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                when (selectedTab) {
                    0 -> DashboardScreen(
                        isPersian = isPersian,
                        snapshot = current,
                        onRefresh = ::refreshDashboard,
                    )
                    1 -> CatalogScreen(
                        isPersian = isPersian,
                        snapshot = current,
                        onMessage = { msg -> scope.launch { snackbarHostState.showSnackbar(msg) } },
                        onChanged = ::refreshDashboard,
                    )
                    2 -> PosInvoiceScreen(
                        isPersian = isPersian,
                        onMessage = { msg -> scope.launch { snackbarHostState.showSnackbar(msg) } },
                        onChanged = ::refreshDashboard,
                    )
                    3 -> LedgerSyncScreen(
                        isPersian = isPersian,
                        snapshot = current,
                        onMessage = { msg -> scope.launch { snackbarHostState.showSnackbar(msg) } },
                        onChanged = ::refreshDashboard,
                    )
                    else -> AuthVaultScreen(
                        isPersian = isPersian,
                        vaultBaseDir = vaultBaseDir,
                        vaultOpen = current != null,
                        serverUrl = serverUrl,
                        onServerUrlChange = { serverUrl = it },
                        accessToken = accessToken,
                        onAccessTokenChange = { accessToken = it },
                        onVaultOpened = {
                            snapshot = it
                            selectedTab = 0
                        },
                        onVaultWiped = { snapshot = null },
                        onRefresh = ::refreshDashboard,
                        onMessage = { msg -> scope.launch { snackbarHostState.showSnackbar(msg) } },
                    )
                }
            }
        }
    }
}
