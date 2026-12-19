package ir.hesabix.app.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AccountBalance
import androidx.compose.material.icons.rounded.CloudDone
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.DarkMode
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Inventory2
import androidx.compose.material.icons.rounded.LightMode
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.PointOfSale
import androidx.compose.material.icons.rounded.Translate
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.UiPreferences
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.ui.components.BrandLogoBadge
import ir.hesabix.app.ui.components.PinLockScreen
import ir.hesabix.app.ui.components.StatusPill
import ir.hesabix.app.ui.screens.ContactsInventoryScreen
import ir.hesabix.app.ui.screens.DashboardScreen
import ir.hesabix.app.ui.screens.HubReportsScreen
import ir.hesabix.app.ui.screens.OnboardingVaultScreen
import ir.hesabix.app.ui.screens.PosInvoiceScreen
import ir.hesabix.app.ui.screens.TreasuryScreen
import ir.hesabix.app.ui.theme.HesabixTheme
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private data class NavDestination(
    val index: Int,
    val labelFa: String,
    val labelEn: String,
    val icon: ImageVector,
)

private val DESTINATIONS = listOf(
    NavDestination(0, "خانه", "Home", Icons.Rounded.Home),
    NavDestination(1, "فروش", "POS", Icons.Rounded.PointOfSale),
    NavDestination(2, "خزانه", "Treasury", Icons.Rounded.AccountBalance),
    NavDestination(3, "اشخاص و کالا", "Catalog", Icons.Rounded.Inventory2),
    NavDestination(4, "بیشتر", "More", Icons.Rounded.GridView),
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HesabixApp(
    vaultBaseDir: String,
    isOnline: Boolean,
    reconnectSignal: Int,
    initialPrefs: UiPreferences,
    onSavePrefs: (UiPreferences) -> Unit,
    canUseBiometric: () -> Boolean,
    onAuthenticateBiometric: (
        title: String,
        subtitle: String,
        negativeText: String,
        onSuccess: () -> Unit,
        onError: (String) -> Unit,
    ) -> Unit,
) {
    var isPersian by remember { mutableStateOf(initialPrefs.isPersian) }
    var darkTheme by remember { mutableStateOf(initialPrefs.darkTheme) }
    var isToman by remember { mutableStateOf(initialPrefs.isToman) }
    var lastSlot by remember { mutableStateOf(initialPrefs.lastSlot) }

    var dashboard by remember { mutableStateOf<FullDashboard?>(null) }
    var selectedTab by remember { mutableIntStateOf(0) }
    var treasuryInitialMode by remember { mutableStateOf("vaults") }
    var contactsInitialSubTab by remember { mutableIntStateOf(-1) }
    var hubInitialSection by remember { mutableStateOf("hub") }
    var pinLocked by remember { mutableStateOf(false) }
    var pinError by remember { mutableStateOf<String?>(null) }
    var isSyncing by remember { mutableStateOf(false) }
    var syncServerUrl by remember { mutableStateOf(initialPrefs.serverUrl) }
    var brandName by remember { mutableStateOf(initialPrefs.brandName) }
    var brandLogoMime by remember { mutableStateOf(initialPrefs.brandLogoMime) }
    var brandLogoBase64 by remember { mutableStateOf(initialPrefs.brandLogoBase64) }
    // Session-scoped Bearer token kept strictly in RAM (never saved to disk).
    var syncBearerToken by remember { mutableStateOf("") }

    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    fun showMessage(msg: String) {
        scope.launch { snackbarHostState.showSnackbar(msg) }
    }

    fun persistPrefs() {
        onSavePrefs(
            UiPreferences(
                isPersian = isPersian,
                darkTheme = darkTheme,
                isToman = isToman,
                lastSlot = lastSlot,
                serverUrl = syncServerUrl.trim(),
                brandName = brandName.trim(),
                brandLogoMime = brandLogoMime.trim(),
                brandLogoBase64 = brandLogoBase64,
            ),
        )
    }

    fun applyBrandingState(newName: String, newMime: String?, newBase64: String?, newServerUrl: String? = null) {
        brandName = newName.trim()
        brandLogoMime = newMime?.trim().orEmpty()
        brandLogoBase64 = newBase64?.trim().orEmpty()
        if (newServerUrl != null) {
            syncServerUrl = newServerUrl.trim()
        }
        persistPrefs()
    }

    fun refreshDashboard(allowAutoSync: Boolean = false) {
        scope.launch {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.dashboardFull() }
            when (res) {
                is BridgeResult.Ok -> {
                    val data = res.data
                    dashboard = data
                    pinLocked = data.pinSet && data.pinLocked
                    if (allowAutoSync &&
                        isOnline &&
                        !isSyncing &&
                        data.pendingOps > 0L &&
                        syncServerUrl.isNotBlank() &&
                        (syncBearerToken.isNotBlank() || data.serverLoggedIn)
                    ) {
                        isSyncing = true
                        val sRes = withContext(Dispatchers.IO) {
                            HesabixNativeBridge.triggerSync(syncServerUrl.trim(), syncBearerToken.trim())
                        }
                        isSyncing = false
                        if (sRes is BridgeResult.Ok) {
                            if (sRes.data.pushedOk > 0 || sRes.data.pulled > 0 || sRes.data.conflicted > 0) {
                                showMessage(
                                    t(
                                        "همگام‌سازی خودکار: ${sRes.data.pushedOk} ارسال، ${sRes.data.pulled} دریافت، ${sRes.data.conflicted} تعارض",
                                        "Auto-synced: ${sRes.data.pushedOk} pushed, ${sRes.data.pulled} pulled, ${sRes.data.conflicted} conflicts",
                                    ),
                                )
                            }
                            val after = withContext(Dispatchers.IO) { HesabixNativeBridge.dashboardFull() }
                            if (after is BridgeResult.Ok) {
                                dashboard = after.data
                            }
                        }
                    }
                }
                is BridgeResult.Err -> showMessage(res.message)
            }
        }
    }

    fun runManualOrReconnectSync(silentWhenEmpty: Boolean) {
        val hasSavedSession = dashboard?.serverLoggedIn == true
        if (!isOnline || isSyncing || syncServerUrl.isBlank() || (syncBearerToken.isBlank() && !hasSavedSession)) {
            if (!silentWhenEmpty && syncServerUrl.isBlank()) {
                showMessage(t("اتصال برقرار شد — برای همگام‌سازی خودکار، سرور و حساب کاربری را در تب سینک تنظیم کنید.", "Back online — configure server URL & sign in on Sync tab."))
            }
            return
        }
        scope.launch {
            isSyncing = true
            val res = withContext(Dispatchers.IO) {
                HesabixNativeBridge.triggerSync(syncServerUrl.trim(), syncBearerToken.trim())
            }
            isSyncing = false
            when (res) {
                is BridgeResult.Ok -> {
                    val sum = res.data
                    if (!silentWhenEmpty || sum.pushedOk > 0 || sum.pulled > 0 || sum.conflicted > 0) {
                        showMessage(
                            t(
                                "همگام‌سازی انجام شد: ${sum.pushedOk} ارسال، ${sum.pulled} دریافت، ${sum.conflicted} تعارض",
                                "Synced: ${sum.pushedOk} pushed, ${sum.pulled} pulled, ${sum.conflicted} conflicts",
                            ),
                        )
                    }
                    refreshDashboard(allowAutoSync = false)
                }
                is BridgeResult.Err -> {
                    if (!silentWhenEmpty) showMessage(res.message)
                }
            }
        }
    }

    LaunchedEffect(reconnectSignal) {
        if (reconnectSignal > 0 && dashboard != null) {
            runManualOrReconnectSync(silentWhenEmpty = false)
        }
    }

    val dir = if (isPersian) LayoutDirection.Rtl else LayoutDirection.Ltr
    HesabixTheme(darkTheme = darkTheme) {
        CompositionLocalProvider(LocalLayoutDirection provides dir) {
            val sem = LocalHesabixColors.current
            val currentDash = dashboard

            if (currentDash == null) {
                Scaffold(snackbarHost = { SnackbarHost(snackbarHostState) }) { padding ->
                    Box(modifier = Modifier.padding(padding)) {
                        OnboardingVaultScreen(
                            isPersian = isPersian,
                            vaultBaseDir = vaultBaseDir,
                            initialSlot = lastSlot,
                            brandName = brandName,
                            brandLogoBase64 = brandLogoBase64.ifBlank { null },
                            serverUrl = syncServerUrl,
                            onServerUrlChange = {
                                syncServerUrl = it
                                persistPrefs()
                            },
                            onBrandingFetched = { normalizedUrl, bName, bMime, bBase64 ->
                                applyBrandingState(bName, bMime, bBase64, normalizedUrl)
                            },
                            onToggleLang = {
                                isPersian = !isPersian
                                persistPrefs()
                            },
                            onVaultOpened = { dash, slot ->
                                lastSlot = slot
                                if (dash.brandName.isNotBlank() && brandName.isBlank()) {
                                    brandName = dash.brandName
                                }
                                if (!dash.brandLogoBase64.isNullOrBlank() && brandLogoBase64.isBlank()) {
                                    brandLogoMime = dash.brandLogoMime.orEmpty()
                                    brandLogoBase64 = dash.brandLogoBase64
                                }
                                if (dash.customServerUrl.isNotBlank() && syncServerUrl.isBlank()) {
                                    syncServerUrl = dash.customServerUrl
                                }
                                persistPrefs()
                                dashboard = dash
                                pinLocked = dash.pinSet && dash.pinLocked
                                pinError = null
                                selectedTab = 0
                            },
                            onMessage = ::showMessage,
                        )
                    }
                }
                return@CompositionLocalProvider
            }

            if (currentDash.pinSet && pinLocked) {
                PinLockScreen(
                    isPersian = isPersian,
                    errorText = pinError,
                    canBiometric = canUseBiometric(),
                    onSubmitPin = { entered ->
                        scope.launch {
                            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.verifyPin(entered) }
                            when (res) {
                                is BridgeResult.Ok -> {
                                    if (res.data) {
                                        pinLocked = false
                                        pinError = null
                                        refreshDashboard()
                                    } else {
                                        pinError = t("رمز عبور اشتباه است.", "Incorrect PIN.")
                                    }
                                }
                                is BridgeResult.Err -> pinError = res.message
                            }
                        }
                    },
                    onBiometricClick = {
                        onAuthenticateBiometric(
                            t("باز کردن قفل حسابیکس", "Unlock Hesabix"),
                            t("با اثر انگشت یا چهره وارد شوید", "Confirm with biometrics"),
                            t("استفاده از رمز عددی", "Use PIN"),
                            {
                                scope.launch {
                                    withContext(Dispatchers.IO) { HesabixNativeBridge.unlockBiometric() }
                                    pinLocked = false
                                    pinError = null
                                    refreshDashboard()
                                }
                            },
                            { err -> pinError = err },
                        )
                    },
                )
                return@CompositionLocalProvider
            }

            Scaffold(
                snackbarHost = { SnackbarHost(snackbarHostState) },
                topBar = {
                    TopAppBar(
                        colors = TopAppBarDefaults.topAppBarColors(
                            containerColor = MaterialTheme.colorScheme.background,
                        ),
                        title = {
                            val headerTitle = brandName.ifBlank { currentDash.businessName }
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                BrandLogoBadge(
                                    logoBase64 = brandLogoBase64.ifBlank { currentDash.brandLogoBase64 },
                                    brandName = headerTitle,
                                    size = 34.dp,
                                    cornerRadius = 10.dp,
                                )
                                Column {
                                    Text(
                                        text = headerTitle,
                                        style = MaterialTheme.typography.titleMedium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        Text(
                                            text = if (isPersian) Formatters.toPersianDigits(currentDash.jalaliToday) else currentDash.isoToday,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = sem.textMuted,
                                        )
                                        StatusPill(
                                            label = if (isOnline) t("آنلاین", "Online") else t("آفلاین", "Offline"),
                                            containerColor = if (isOnline) sem.positiveContainer else sem.warningContainer,
                                            contentColor = if (isOnline) sem.positive else sem.warning,
                                            icon = if (isOnline) Icons.Rounded.CloudDone else Icons.Rounded.CloudOff,
                                        )
                                    }
                                }
                            }
                        },
                        actions = {
                            if (currentDash.pinSet) {
                                IconButton(
                                    onClick = {
                                        scope.launch {
                                            withContext(Dispatchers.IO) { HesabixNativeBridge.lockNow() }
                                            pinLocked = true
                                        }
                                    },
                                ) {
                                    Icon(Icons.Rounded.Lock, contentDescription = t("قفل کردن", "Lock"))
                                }
                            }
                            IconButton(
                                onClick = {
                                    darkTheme = !darkTheme
                                    persistPrefs()
                                },
                            ) {
                                Icon(
                                    if (darkTheme) Icons.Rounded.LightMode else Icons.Rounded.DarkMode,
                                    contentDescription = t("تغییر تم", "Toggle theme"),
                                )
                            }
                            IconButton(
                                onClick = {
                                    isPersian = !isPersian
                                    persistPrefs()
                                },
                            ) {
                                Icon(Icons.Rounded.Translate, contentDescription = t("تغییر زبان", "Toggle language"))
                            }
                        },
                    )
                },
                bottomBar = {
                    NavigationBar(containerColor = MaterialTheme.colorScheme.surface) {
                        DESTINATIONS.forEach { dest ->
                            NavigationBarItem(
                                selected = selectedTab == dest.index,
                                onClick = {
                                    if (dest.index == 4) hubInitialSection = "hub"
                                    selectedTab = dest.index
                                },
                                icon = {
                                    Icon(
                                        imageVector = dest.icon,
                                        contentDescription = if (isPersian) dest.labelFa else dest.labelEn,
                                        modifier = Modifier.size(22.dp),
                                    )
                                },
                                label = {
                                    Text(
                                        text = if (isPersian) dest.labelFa else dest.labelEn,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                },
                            )
                        }
                    }
                },
            ) { innerPadding ->
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding),
                ) {
                    AnimatedContent(
                        targetState = selectedTab,
                        transitionSpec = { fadeIn() togetherWith fadeOut() },
                        label = "mainTabs",
                    ) { tab ->
                        when (tab) {
                            0 -> DashboardScreen(
                                isPersian = isPersian,
                                isToman = isToman,
                                isOnline = isOnline,
                                isSyncing = isSyncing,
                                dashboard = currentDash,
                                onToggleUnit = {
                                    isToman = !isToman
                                    persistPrefs()
                                },
                                onSyncNow = {
                                    hubInitialSection = "sync"
                                    selectedTab = 4
                                },
                                onQuickAction = { action ->
                                    when (action) {
                                        "pos" -> selectedTab = 1
                                        "treasury_entry" -> {
                                            treasuryInitialMode = "entry"
                                            selectedTab = 2
                                        }
                                        "expense" -> {
                                            treasuryInitialMode = "expense"
                                            selectedTab = 2
                                        }
                                        "checks" -> {
                                            treasuryInitialMode = "checks"
                                            selectedTab = 2
                                        }
                                        "sms" -> {
                                            treasuryInitialMode = "sms"
                                            selectedTab = 2
                                        }
                                        "warehouse" -> {
                                            contactsInitialSubTab = 2
                                            selectedTab = 3
                                        }
                                        "journal" -> {
                                            hubInitialSection = "journal"
                                            selectedTab = 4
                                        }
                                        "reports" -> {
                                            hubInitialSection = "reports"
                                            selectedTab = 4
                                        }
                                        "sync" -> {
                                            hubInitialSection = "sync"
                                            selectedTab = 4
                                        }
                                    }
                                },
                            )

                            1 -> PosInvoiceScreen(
                                isPersian = isPersian,
                                isToman = isToman,
                                dashboard = currentDash,
                                onRefresh = { refreshDashboard(allowAutoSync = true) },
                                onMessage = ::showMessage,
                            )

                            2 -> TreasuryScreen(
                                isPersian = isPersian,
                                isToman = isToman,
                                dashboard = currentDash,
                                initialMode = treasuryInitialMode,
                                onModeConsumed = { treasuryInitialMode = "vaults" },
                                onRefresh = { refreshDashboard(allowAutoSync = true) },
                                onMessage = ::showMessage,
                            )

                            3 -> ContactsInventoryScreen(
                                isPersian = isPersian,
                                isToman = isToman,
                                dashboard = currentDash,
                                initialSubTab = contactsInitialSubTab,
                                onSubTabConsumed = { contactsInitialSubTab = -1 },
                                onRefresh = { refreshDashboard(allowAutoSync = true) },
                                onMessage = ::showMessage,
                            )

                            else -> HubReportsScreen(
                                isPersian = isPersian,
                                isToman = isToman,
                                darkTheme = darkTheme,
                                canBiometric = canUseBiometric(),
                                dashboard = currentDash,
                                vaultBaseDir = vaultBaseDir,
                                syncServerUrl = syncServerUrl,
                                syncBearerToken = syncBearerToken,
                                isSyncing = isSyncing,
                                brandName = brandName.ifBlank { currentDash.brandName },
                                brandLogoMime = brandLogoMime.ifBlank { currentDash.brandLogoMime.orEmpty() },
                                brandLogoBase64 = brandLogoBase64.ifBlank { currentDash.brandLogoBase64.orEmpty() },
                                onSyncServerUrlChange = {
                                    syncServerUrl = it
                                    persistPrefs()
                                },
                                onSyncBearerTokenChange = { syncBearerToken = it },
                                onBrandingChanged = { newName, newMime, newBase64, newUrl ->
                                    applyBrandingState(newName, newMime, newBase64, newUrl)
                                },
                                onManualSync = { runManualOrReconnectSync(silentWhenEmpty = false) },
                                initialSection = hubInitialSection,
                                onSectionConsumed = { hubInitialSection = "hub" },
                                onToggleTheme = {
                                    darkTheme = !darkTheme
                                    persistPrefs()
                                },
                                onToggleLang = {
                                    isPersian = !isPersian
                                    persistPrefs()
                                },
                                onToggleUnit = {
                                    isToman = !isToman
                                    persistPrefs()
                                },
                                onRefresh = { refreshDashboard(allowAutoSync = true) },
                                onMessage = ::showMessage,
                                onLoggedOut = {
                                    syncBearerToken = ""
                                    dashboard = null
                                    pinLocked = false
                                    pinError = null
                                    selectedTab = 0
                                },
                            )
                        }
                    }
                }
            }
        }
    }
}
