package ir.hesabix.app.ui.screens

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AccountTree
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Assessment
import androidx.compose.material.icons.rounded.Business
import androidx.compose.material.icons.rounded.CloudSync
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Logout
import androidx.compose.material.icons.rounded.MenuBook
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.VerifiedUser
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.FinancialReportsSnapshot
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.ServerSyncClientsResult
import ir.hesabix.app.ui.components.BrandLogoBadge
import ir.hesabix.app.ui.components.EmptyStateView
import ir.hesabix.app.ui.components.MetricTile
import ir.hesabix.app.ui.components.SectionHeader
import ir.hesabix.app.ui.components.StatusPill
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.math.BigDecimal
import kotlin.math.max

@Composable
fun HubReportsScreen(
    isPersian: Boolean,
    isToman: Boolean,
    darkTheme: Boolean,
    canBiometric: Boolean,
    dashboard: FullDashboard,
    vaultBaseDir: String,
    syncServerUrl: String,
    syncBearerToken: String,
    isSyncing: Boolean,
    brandName: String,
    brandLogoMime: String,
    brandLogoBase64: String,
    onSyncServerUrlChange: (String) -> Unit,
    onSyncBearerTokenChange: (String) -> Unit,
    onBrandingChanged: (brandName: String, logoMime: String?, logoBase64: String?, serverUrl: String?) -> Unit,
    onManualSync: () -> Unit,
    initialSection: String = "hub",
    onSectionConsumed: () -> Unit,
    onToggleTheme: () -> Unit,
    onToggleLang: () -> Unit,
    onToggleUnit: () -> Unit,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
    onLoggedOut: () -> Unit,
) {
    val sem = LocalHesabixColors.current
    var section by remember { mutableStateOf(initialSection) }
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    LaunchedEffect(initialSection) {
        if (initialSection != "hub") {
            section = initialSection
            onSectionConsumed()
        }
    }

    if (section == "hub") {
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(key = "hub_banner") {
                Surface(
                    shape = RoundedCornerShape(20.dp),
                    color = MaterialTheme.colorScheme.surface,
                    border = BorderStroke(1.dp, sem.cardBorder),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(
                        modifier = Modifier.padding(16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(48.dp)
                                .clip(RoundedCornerShape(14.dp))
                                .background(MaterialTheme.colorScheme.primaryContainer),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Icons.Rounded.Business, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(26.dp))
                        }
                        Column(modifier = Modifier.weight(1f)) {
                            Text(dashboard.businessName, style = MaterialTheme.typography.titleMedium)
                            Text(
                                "${t("فضای کاری", "Slot")}: ${dashboard.businessSlot} • ${Formatters.toPersianDigits(dashboard.jalaliToday)}",
                                style = MaterialTheme.typography.labelSmall,
                                color = sem.textMuted,
                            )
                        }
                        StatusPill(
                            label = if (dashboard.pinSet) t("PIN فعال", "PIN On") else t("بدون PIN", "No PIN"),
                            containerColor = if (dashboard.pinSet) sem.positiveContainer else sem.warningContainer,
                            contentColor = if (dashboard.pinSet) sem.positive else sem.warning,
                        )
                    }
                }
            }

            item(key = "sec_finance") { SectionHeader(t("امور مالی و حسابداری", "Accounting & Reports")) }
            item(key = "tile_reports") {
                HubMenuRow(
                    icon = Icons.Rounded.Assessment,
                    tint = sem.positive,
                    container = sem.positiveContainer,
                    title = t("گزارش‌های مالی جامع", "Financial Reports"),
                    subtitle = t("سود و زیان، تراز آزمایشی، ترازنامه، بدهکاران/بستانکاران و خروجی CSV", "P&L, Trial Balance, Balance Sheet, AR/AP & CSV export"),
                    onClick = { section = "reports" },
                )
            }
            item(key = "tile_journal") {
                HubMenuRow(
                    icon = Icons.Rounded.MenuBook,
                    tint = sem.info,
                    container = sem.infoContainer,
                    title = t("اسناد دستی و کدینگ حساب‌ها", "Manual Journal & CoA"),
                    subtitle = t("ثبت سند دوبل چندردیفه و افزودن حساب جدید به درخت حساب‌ها", "Double-entry multi-line vouchers & Chart of Accounts"),
                    onClick = { section = "journal" },
                )
            }

            item(key = "sec_system") { SectionHeader(t("همگام‌سازی، امنیت و تنظیمات", "Sync, Security & Settings")) }
            item(key = "tile_sync") {
                HubMenuRow(
                    icon = Icons.Rounded.CloudSync,
                    tint = MaterialTheme.colorScheme.primary,
                    container = MaterialTheme.colorScheme.primaryContainer,
                    title = t("همگام‌سازی و رفع تعارض‌ها", "Server Sync & Conflicts"),
                    subtitle = t(
                        "${Formatters.toPersianDigits(dashboard.pendingOps.toString())} عملیات در صف • ${Formatters.toPersianDigits(dashboard.openConflicts.toString())} تعارض باز",
                        "${dashboard.pendingOps} queued ops • ${dashboard.openConflicts} open conflicts",
                    ),
                    onClick = { section = "sync" },
                )
            }
            item(key = "tile_settings") {
                HubMenuRow(
                    icon = Icons.Rounded.Settings,
                    tint = sem.warning,
                    container = sem.warningContainer,
                    title = t("تنظیمات، رمز PIN و فضای کاری", "Settings, PIN & Workspaces"),
                    subtitle = t("واحد پول، نرخ مالیات پیش‌فرض، تم تاریک/روشن، زبان و خروج امن", "Currency unit, default VAT, theme, language & safe logout"),
                    onClick = { section = "settings" },
                )
            }

            item(key = "sec_roadmap") { SectionHeader(t("شفافیت پوشش قابلیت‌ها", "Feature Parity Audit")) }
            item(key = "tile_parity") {
                HubMenuRow(
                    icon = Icons.Rounded.AccountTree,
                    tint = sem.info,
                    container = sem.infoContainer,
                    title = t("نقشه کامل ۱۷۳ روتر حسابیکس", "Complete 173-Router Parity Map"),
                    subtitle = t("وضعیت شفاف هسته Wave 1 در برابر افزونه‌های Waves 3–6", "Honest status of Wave 1 Core vs Waves 3–6 plugin modules"),
                    onClick = { section = "parity" },
                )
            }
        }
        return
    }

    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 8.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            IconButton(onClick = { section = "hub" }) {
                Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = t("بازگشت", "Back"))
            }
            val heading = when (section) {
                "reports" -> t("گزارش‌های مالی", "Financial Reports")
                "journal" -> t("سند دستی و کدینگ حساب‌ها", "Journal & CoA")
                "sync" -> t("همگام‌سازی و تعارض‌ها", "Sync & Conflicts")
                "settings" -> t("تنظیمات و امنیت", "Settings & Security")
                else -> t("ممیزی پوشش ۱۷۳ روتر", "173-Router Parity Map")
            }
            Text(heading, style = MaterialTheme.typography.titleMedium)
        }
        HorizontalDivider(color = sem.cardBorder)

        when (section) {
            "reports" -> ReportsSubScreen(isPersian, isToman, onMessage)
            "journal" -> JournalSubScreen(isPersian, isToman, dashboard, onRefresh, onMessage)
            "sync" -> SyncSubScreen(
                isPersian = isPersian,
                dashboard = dashboard,
                serverUrl = syncServerUrl,
                bearerToken = syncBearerToken,
                syncing = isSyncing,
                onServerUrlChange = onSyncServerUrlChange,
                onBearerTokenChange = onSyncBearerTokenChange,
                onBrandingFetched = { newName, newMime, newBase64, newUrl ->
                    onBrandingChanged(newName, newMime, newBase64, newUrl)
                },
                onSyncNow = onManualSync,
                onRefresh = onRefresh,
                onMessage = onMessage,
            )
            "settings" -> SettingsSubScreen(
                isPersian = isPersian,
                isToman = isToman,
                darkTheme = darkTheme,
                canBiometric = canBiometric,
                dashboard = dashboard,
                vaultBaseDir = vaultBaseDir,
                brandName = brandName,
                brandLogoMime = brandLogoMime,
                brandLogoBase64 = brandLogoBase64,
                syncServerUrl = syncServerUrl,
                syncBearerToken = syncBearerToken,
                onBrandingChanged = onBrandingChanged,
                onToggleTheme = onToggleTheme,
                onToggleLang = onToggleLang,
                onToggleUnit = onToggleUnit,
                onRefresh = onRefresh,
                onMessage = onMessage,
                onLoggedOut = onLoggedOut,
            )
            else -> ParityRoadmapSubScreen(isPersian)
        }
    }
}

@Composable
private fun HubMenuRow(
    icon: ImageVector,
    tint: Color,
    container: Color,
    title: String,
    subtitle: String,
    onClick: () -> Unit,
) {
    val sem = LocalHesabixColors.current
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, sem.cardBorder),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(44.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(container),
                contentAlignment = Alignment.Center,
            ) {
                Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(22.dp))
            }
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(title, style = MaterialTheme.typography.titleSmall)
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = sem.textMuted, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun ReportsSubScreen(
    isPersian: Boolean,
    isToman: Boolean,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    var snapshot by remember { mutableStateOf<FinancialReportsSnapshot?>(null) }

    LaunchedEffect(Unit) {
        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.financialReports() }
        if (res is BridgeResult.Ok) snapshot = res.data else if (res is BridgeResult.Err) onMessage(res.message)
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "export_btn") {
            Button(
                onClick = {
                    scope.launch {
                        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.exportCsv() }
                        when (res) {
                            is BridgeResult.Ok -> Formatters.shareText(context, res.data.first, res.data.second)
                            is BridgeResult.Err -> onMessage(res.message)
                        }
                    }
                },
                shape = RoundedCornerShape(14.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text(t("خروجی و اشتراک‌گذاری CSV (ایمن در اکسل)", "Export Formula-Safe CSV"))
            }
        }

        val rep = snapshot
        if (rep == null) {
            item { Text(t("در حال محاسبه گزارش‌ها…", "Computing reports…"), color = sem.textMuted) }
        } else {
            item(key = "pnl") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeader(t("سود و زیان", "Profit & Loss"))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MetricTile(t("درآمد", "Revenue"), Formatters.formatMoney(rep.revenue, isToman, isPersian), sem.positive, Icons.Rounded.Assessment, Modifier.weight(1f))
                        MetricTile(t("هزینه", "Expenses"), Formatters.formatMoney(rep.expenses, isToman, isPersian), sem.negative, Icons.Rounded.Assessment, Modifier.weight(1f))
                    }
                    MetricTile(t("سود خالص", "Net Profit"), Formatters.formatMoney(rep.netProfit, isToman, isPersian), MaterialTheme.colorScheme.primary, Icons.Rounded.VerifiedUser, Modifier.fillMaxWidth())
                }
            }
            item(key = "bs") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeader(t("ترازنامه", "Balance Sheet"))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MetricTile(t("دارایی‌ها", "Assets"), Formatters.formatMoney(rep.assets, isToman, isPersian), sem.info, Icons.Rounded.AccountTree, Modifier.weight(1f))
                        MetricTile(t("بدهی‌ها", "Liabilities"), Formatters.formatMoney(rep.liabilities, isToman, isPersian), sem.warning, Icons.Rounded.AccountTree, Modifier.weight(1f))
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MetricTile(t("حقوق صاحبان سهام", "Equity"), Formatters.formatMoney(rep.equity, isToman, isPersian), sem.positive, Icons.Rounded.AccountTree, Modifier.weight(1f))
                        MetricTile(t("ارزش موجودی انبار", "Inventory Value"), Formatters.formatMoney(rep.inventoryValue, isToman, isPersian), MaterialTheme.colorScheme.primary, Icons.Rounded.Tune, Modifier.weight(1f))
                    }
                }
            }
            item(key = "tb_header") { SectionHeader(t("تراز آزمایشی حساب‌ها", "Trial Balance")) }
            items(rep.trialBalance, key = { it.accountCode }) { row ->
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.surface,
                    border = BorderStroke(1.dp, sem.cardBorder),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(12.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text("${row.accountCode} • ${row.accountName}", style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                "${t("بد", "Dr")}: ${Formatters.formatMoney(row.debit, isToman, isPersian, false)}  |  ${t("بس", "Cr")}: ${Formatters.formatMoney(row.credit, isToman, isPersian, false)}",
                                style = MaterialTheme.typography.labelSmall,
                                color = sem.textMuted,
                            )
                        }
                        Text(Formatters.formatMoney(row.net, isToman, isPersian), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    }
                }
            }
            if (rep.debtors.isNotEmpty()) {
                item(key = "debtors_header") { SectionHeader(t("بدهکاران (طلب‌های ما)", "Debtors (Receivables)")) }
                items(rep.debtors, key = { "dr-${it.id}" }) { p ->
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, sem.cardBorder),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(12.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text(p.name, style = MaterialTheme.typography.bodyMedium)
                            Text(Formatters.formatMoney(p.amount, isToman, isPersian), style = MaterialTheme.typography.titleSmall, color = sem.positive)
                        }
                    }
                }
            }
            if (rep.creditors.isNotEmpty()) {
                item(key = "creditors_header") { SectionHeader(t("بستانکاران (بدهی‌های ما)", "Creditors (Payables)")) }
                items(rep.creditors, key = { "cr-${it.id}" }) { p ->
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, sem.cardBorder),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(12.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text(p.name, style = MaterialTheme.typography.bodyMedium)
                            Text(Formatters.formatMoney(p.amount, isToman, isPersian), style = MaterialTheme.typography.titleSmall, color = sem.negative)
                        }
                    }
                }
            }
        }
    }
}

private data class JournalDraftRow(
    val id: Long,
    val accountCode: String,
    val debit: String,
    val credit: String,
)

@Composable
private fun JournalSubScreen(
    isPersian: Boolean,
    isToman: Boolean,
    dashboard: FullDashboard,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")

    var desc by remember { mutableStateOf("") }
    val draftLines = remember {
        mutableStateListOf(
            JournalDraftRow(1L, dashboard.accounts.firstOrNull()?.code ?: "10101", "", ""),
            JournalDraftRow(2L, dashboard.accounts.getOrNull(1)?.code ?: "40101", "", ""),
        )
    }

    var newAccCode by remember { mutableStateOf("") }
    var newAccName by remember { mutableStateOf("") }
    var newAccType by remember { mutableStateOf("expense") }

    val totalDr = draftLines.fold(BigDecimal.ZERO) { a, l -> a + Formatters.parseBigDecimalOrZero(Formatters.toRialAmount(l.debit, isToman)) }
    val totalCr = draftLines.fold(BigDecimal.ZERO) { a, l -> a + Formatters.parseBigDecimalOrZero(Formatters.toRialAmount(l.credit, isToman)) }
    val isBalanced = totalDr > BigDecimal.ZERO && totalDr.compareTo(totalCr) == 0

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "jv_header") {
            Surface(
                shape = RoundedCornerShape(18.dp),
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, sem.cardBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(t("ثبت سند حسابداری دوبل", "Post Balanced Journal Voucher"), style = MaterialTheme.typography.titleSmall)
                    OutlinedTextField(value = desc, onValueChange = { desc = it }, label = { Text(t("شرح سند", "Voucher Description")) }, singleLine = true, modifier = Modifier.fillMaxWidth())

                    draftLines.forEachIndexed { idx, row ->
                        Surface(shape = RoundedCornerShape(12.dp), color = sem.cardElevated, modifier = Modifier.fillMaxWidth()) {
                            Column(modifier = Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Row(horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                                    Text("${t("ردیف", "Line")} ${idx + 1}", style = MaterialTheme.typography.labelSmall)
                                    if (draftLines.size > 2) {
                                        IconButton(onClick = { draftLines.removeAt(idx) }, modifier = Modifier.size(26.dp)) {
                                            Icon(Icons.Rounded.DeleteOutline, contentDescription = null, tint = sem.negative, modifier = Modifier.size(16.dp))
                                        }
                                    }
                                }
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    items(dashboard.accounts.take(16), key = { "${row.id}-${it.code}" }) { a ->
                                        FilterChip(
                                            selected = row.accountCode == a.code,
                                            onClick = { draftLines[idx] = row.copy(accountCode = a.code) },
                                            label = { Text("${a.code} ${a.name}", maxLines = 1) },
                                        )
                                    }
                                }
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    OutlinedTextField(
                                        value = row.debit,
                                        onValueChange = { draftLines[idx] = row.copy(debit = it) },
                                        label = { Text(t("بدهکار ($unitLabel)", "Debit")) },
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                        singleLine = true,
                                        modifier = Modifier.weight(1f),
                                    )
                                    OutlinedTextField(
                                        value = row.credit,
                                        onValueChange = { draftLines[idx] = row.copy(credit = it) },
                                        label = { Text(t("بستانکار ($unitLabel)", "Credit")) },
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                        singleLine = true,
                                        modifier = Modifier.weight(1f),
                                    )
                                }
                            }
                        }
                    }

                    OutlinedButton(
                        onClick = { draftLines.add(JournalDraftRow(System.nanoTime(), dashboard.accounts.firstOrNull()?.code ?: "10101", "", "")) },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text(t("افزودن ردیف", "Add Line"))
                    }

                    StatusPill(
                        label = if (isBalanced) {
                            t("تراز است ✓ (${Formatters.formatMoney(totalDr.toPlainString(), isToman, isPersian)})", "Balanced ✓")
                        } else {
                            t("اختلاف تراز: ${Formatters.formatMoney((totalDr - totalCr).abs().toPlainString(), isToman, isPersian)}", "Unbalanced Δ ${Formatters.formatMoney((totalDr - totalCr).abs().toPlainString(), isToman, isPersian)}")
                        },
                        containerColor = if (isBalanced) sem.positiveContainer else sem.negativeContainer,
                        contentColor = if (isBalanced) sem.positive else sem.negative,
                    )

                    Button(
                        onClick = {
                            val triples = draftLines.map {
                                Triple(
                                    it.accountCode,
                                    Formatters.toRialAmount(it.debit, isToman),
                                    Formatters.toRialAmount(it.credit, isToman),
                                )
                            }
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.postJournalVoucher(dashboard.isoToday, desc.trim(), triples)
                                }
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        desc = ""
                                        draftLines.clear()
                                        draftLines.add(JournalDraftRow(System.nanoTime(), dashboard.accounts.firstOrNull()?.code ?: "10101", "", ""))
                                        draftLines.add(JournalDraftRow(System.nanoTime() + 1, dashboard.accounts.getOrNull(1)?.code ?: "40101", "", ""))
                                        onMessage(t("سند حسابداری ثبت شد (${res.data})", "Voucher posted (${res.data})"))
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        enabled = isBalanced,
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(48.dp),
                    ) {
                        Text(t("ثبت سند دوبل", "Post Voucher"))
                    }
                }
            }
        }

        item(key = "add_acct") {
            Surface(
                shape = RoundedCornerShape(18.dp),
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, sem.cardBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(t("افزودن حساب جدید به کدینگ", "Add Account to CoA"), style = MaterialTheme.typography.titleSmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(value = newAccCode, onValueChange = { newAccCode = it }, label = { Text(t("کد", "Code")) }, singleLine = true, modifier = Modifier.weight(0.7f))
                        OutlinedTextField(value = newAccName, onValueChange = { newAccName = it }, label = { Text(t("نام حساب", "Name")) }, singleLine = true, modifier = Modifier.weight(1.3f))
                    }
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(
                            "asset" to t("دارایی", "Asset"),
                            "liability" to t("بدهی", "Liability"),
                            "equity" to t("سرمایه", "Equity"),
                            "revenue" to t("درآمد", "Revenue"),
                            "expense" to t("هزینه", "Expense"),
                        ).forEach { (tp, label) ->
                            item { FilterChip(selected = newAccType == tp, onClick = { newAccType = tp }, label = { Text(label) }) }
                        }
                    }
                    OutlinedButton(
                        onClick = {
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.createAccount(newAccCode.trim(), newAccName.trim(), newAccType)
                                }
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        newAccCode = ""
                                        newAccName = ""
                                        onMessage(t("حساب جدید ایجاد شد.", "Account created."))
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        enabled = newAccCode.isNotBlank() && newAccName.isNotBlank(),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(t("ایجاد حساب", "Create Account"))
                    }
                }
            }
        }
    }
}

@Composable
private fun SyncSubScreen(
    isPersian: Boolean,
    dashboard: FullDashboard,
    serverUrl: String,
    bearerToken: String,
    syncing: Boolean,
    onServerUrlChange: (String) -> Unit,
    onBearerTokenChange: (String) -> Unit,
    onBrandingFetched: (brandName: String, logoMime: String?, logoBase64: String?, serverUrl: String) -> Unit,
    onSyncNow: () -> Unit,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var fetchingBrand by remember { mutableStateOf(false) }
    var loadingClients by remember { mutableStateOf(false) }
    var loggingIn by remember { mutableStateOf(false) }
    var loginIdentifier by remember { mutableStateOf("") }
    var loginPassword by remember { mutableStateOf("") }
    var serverSyncStatus by remember { mutableStateOf<ServerSyncClientsResult?>(null) }
    val hasAuth = bearerToken.isNotBlank() || dashboard.serverLoggedIn
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "sync_form") {
            Surface(
                shape = RoundedCornerShape(18.dp),
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, sem.cardBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(t("اتصال به سرور حسابیکس", "Connect to Hesabix Server"), style = MaterialTheme.typography.titleSmall)
                    OutlinedTextField(value = serverUrl, onValueChange = onServerUrlChange, label = { Text(t("آدرس سرور (https://...)", "Server URL (https://...)")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedButton(
                        onClick = {
                            if (serverUrl.isBlank()) return@OutlinedButton
                            fetchingBrand = true
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.fetchRemoteBranding(
                                        serverUrl.trim(),
                                        bearerToken.trim().ifBlank { null },
                                    )
                                }
                                fetchingBrand = false
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        onBrandingFetched(
                                            res.data.brandName,
                                            res.data.logoMime,
                                            res.data.logoBase64,
                                            res.data.serverUrl,
                                        )
                                        onMessage(
                                            t(
                                                "آدرس ذخیره و برند «${res.data.brandName}» دریافت شد.",
                                                "Server saved & brand '${res.data.brandName}' loaded.",
                                            ),
                                        )
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        enabled = !fetchingBrand && serverUrl.isNotBlank(),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            if (fetchingBrand) {
                                t("در حال دریافت برند…", "Fetching brand…")
                            } else {
                                t("ذخیره آدرس و دریافت برند", "Save URL & Fetch Brand")
                            },
                        )
                    }
                    if (dashboard.serverLoggedIn) {
                        Surface(
                            shape = RoundedCornerShape(12.dp),
                            color = sem.positiveContainer,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Row(
                                modifier = Modifier.padding(10.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    t(
                                        "متصل با: ${dashboard.serverUserEmail ?: "حساب سرور"} (ذخیرهٔ رمزنگاری‌شده)",
                                        "Signed in: ${dashboard.serverUserEmail ?: "server account"} (encrypted)",
                                    ),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = sem.positive,
                                    modifier = Modifier.weight(1f),
                                )
                                TextButton(
                                    onClick = {
                                        scope.launch {
                                            withContext(Dispatchers.IO) {
                                                HesabixNativeBridge.serverLogout(serverUrl.trim())
                                            }
                                            onBearerTokenChange("")
                                            onMessage(t("نشست سرور بسته شد (اطلاعات آفلاین حفظ شد).", "Signed out from server (local data kept)."))
                                            onRefresh()
                                        }
                                    },
                                ) {
                                    Text(t("خروج سرور", "Sign Out"), color = sem.negative)
                                }
                            }
                        }
                    } else {
                        OutlinedTextField(
                            value = loginIdentifier,
                            onValueChange = { loginIdentifier = it },
                            label = { Text(t("ایمیل یا موبایل", "Email or Mobile")) },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = loginPassword,
                            onValueChange = { loginPassword = it },
                            label = { Text(t("رمز عبور حساب سرور", "Server Password")) },
                            visualTransformation = PasswordVisualTransformation(),
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Button(
                            onClick = {
                                if (serverUrl.isBlank() || loginIdentifier.isBlank() || loginPassword.isBlank()) return@Button
                                loggingIn = true
                                scope.launch {
                                    val res = withContext(Dispatchers.IO) {
                                        HesabixNativeBridge.serverLogin(
                                            serverUrl.trim(),
                                            loginIdentifier.trim(),
                                            loginPassword,
                                        )
                                    }
                                    loggingIn = false
                                    when (res) {
                                        is BridgeResult.Ok -> {
                                            loginPassword = ""
                                            onMessage(t("وارد شدید — نشست تا ۳۰ روز در خزانه رمزنگاری‌شده حفظ می‌شود.", "Signed in — session saved encrypted in SQLCipher (30d refresh)."))
                                            onRefresh()
                                        }
                                        is BridgeResult.Err -> onMessage(res.message)
                                    }
                                }
                            },
                            enabled = !loggingIn && serverUrl.isNotBlank() && loginIdentifier.isNotBlank() && loginPassword.isNotBlank(),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text(if (loggingIn) t("در حال ورود…", "Signing in…") else t("ورود و ذخیره امن در خزانه", "Sign In & Save Securely"))
                        }
                    }
                    OutlinedTextField(value = bearerToken, onValueChange = onBearerTokenChange, label = { Text(t("توکن دستی (اختیاری)", "Manual Bearer Token (optional)")) }, visualTransformation = PasswordVisualTransformation(), singleLine = true, modifier = Modifier.fillMaxWidth())
                    Button(
                        onClick = onSyncNow,
                        enabled = !syncing && serverUrl.isNotBlank() && hasAuth,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(if (syncing) t("در حال همگام‌سازی…", "Syncing…") else t("همگام‌سازی الان", "Sync Now"))
                    }
                    Text(
                        t("توکن‌های نشست به‌صورت رمزنگاری‌شده داخل خزانه AES-256 SQLCipher ذخیره می‌شوند (نه SharedPreferences) و تا ۳۰ روز به‌طور خودکار تمدید می‌گردند.", "Session tokens are encrypted inside your AES-256 SQLCipher vault (never SharedPreferences) and auto-refresh for 30 days until explicit sign out."),
                        style = MaterialTheme.typography.labelSmall,
                        color = sem.textMuted,
                    )
                    HorizontalDivider(color = sem.cardBorder)
                    Text(
                        t("آخرین سینک محلی: ${dashboard.lastSyncAt ?: "—"}", "Local last sync: ${dashboard.lastSyncAt ?: "—"}"),
                        style = MaterialTheme.typography.bodySmall,
                        color = sem.textMuted,
                    )
                    OutlinedButton(
                        onClick = {
                            if (serverUrl.isBlank() || !hasAuth) return@OutlinedButton
                            loadingClients = true
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.fetchSyncClients(serverUrl.trim(), bearerToken.trim())
                                }
                                loadingClients = false
                                when (res) {
                                    is BridgeResult.Ok -> serverSyncStatus = res.data
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        enabled = !loadingClients && serverUrl.isNotBlank() && hasAuth,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            if (loadingClients) {
                                t("در حال بررسی سرور…", "Checking server…")
                            } else {
                                t("وضعیت آخرین سینک روی سرور", "Check Server Sync Status")
                            },
                        )
                    }
                    serverSyncStatus?.let { status ->
                        Surface(
                            shape = RoundedCornerShape(12.dp),
                            color = sem.cardElevated,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(modifier = Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(
                                    t(
                                        "این دستگاه (${status.currentDeviceId.take(8)}): ${status.myStatus?.lastSyncAt ?: "ثبت نشده"}",
                                        "This device (${status.currentDeviceId.take(8)}): ${status.myStatus?.lastSyncAt ?: "never synced"}",
                                    ),
                                    style = MaterialTheme.typography.bodySmall,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                status.clients.forEach { c ->
                                    Text(
                                        "• ${(c.clientName ?: c.deviceId.take(8))} (${c.platform ?: "unknown"}) — ${c.lastSyncAt} | lag=${c.lagEvents}",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = sem.textMuted,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        item(key = "conflicts_header") { SectionHeader(t("صف تعارض‌های همگام‌سازی", "Sync Conflicts")) }
        if (dashboard.conflicts.isEmpty()) {
            item {
                EmptyStateView(
                    icon = Icons.Rounded.VerifiedUser,
                    title = t("تعارض بازی وجود ندارد", "Zero open conflicts"),
                    subtitle = t("تمامی اسناد شما با سرور یا خزانه محلی هماهنگ هستند.", "All local records are clean."),
                )
            }
        } else {
            items(dashboard.conflicts, key = { it.id }) { c ->
                Surface(
                    shape = RoundedCornerShape(16.dp),
                    color = MaterialTheme.colorScheme.surface,
                    border = BorderStroke(1.dp, sem.negative.copy(alpha = 0.4f)),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("${c.entityType} • ${c.reason}", style = MaterialTheme.typography.titleSmall, color = sem.negative)
                        Text(c.message, style = MaterialTheme.typography.bodySmall)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            listOf("accept_server" to t("پذیرش سرور", "Accept Server"), "rebase_and_resubmit" to t("بازارسال", "Rebase"), "export_payload" to t("خروجی", "Export")).forEach { (strategy, label) ->
                                OutlinedButton(
                                    onClick = {
                                        scope.launch {
                                            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.resolveConflict(c.id, strategy) }
                                            when (res) {
                                                is BridgeResult.Ok -> {
                                                    if (strategy == "export_payload") {
                                                        Formatters.shareText(context, "Conflict Payload", res.data)
                                                    } else {
                                                        onMessage(t("تعارض برطرف شد.", "Conflict resolved."))
                                                    }
                                                    onRefresh()
                                                }
                                                is BridgeResult.Err -> onMessage(res.message)
                                            }
                                        }
                                    },
                                ) {
                                    Text(label, maxLines = 1)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsSubScreen(
    isPersian: Boolean,
    isToman: Boolean,
    darkTheme: Boolean,
    canBiometric: Boolean,
    dashboard: FullDashboard,
    vaultBaseDir: String,
    brandName: String,
    brandLogoMime: String,
    brandLogoBase64: String,
    syncServerUrl: String,
    syncBearerToken: String,
    onBrandingChanged: (brandName: String, logoMime: String?, logoBase64: String?, serverUrl: String?) -> Unit,
    onToggleTheme: () -> Unit,
    onToggleLang: () -> Unit,
    onToggleUnit: () -> Unit,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
    onLoggedOut: () -> Unit,
) {
    val sem = LocalHesabixColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    var bName by remember(dashboard.businessName) { mutableStateOf(dashboard.businessName) }
    var editBrandName by remember(brandName) { mutableStateOf(brandName.ifBlank { dashboard.businessName }) }
    var editLogoMime by remember(brandLogoMime) { mutableStateOf(brandLogoMime.ifBlank { null }) }
    var editLogoBase64 by remember(brandLogoBase64) { mutableStateOf(brandLogoBase64.ifBlank { null }) }
    var clearLogoPending by remember { mutableStateOf(false) }
    var pushInstanceWide by remember { mutableStateOf(false) }
    var savingBrandRemote by remember { mutableStateOf(false) }
    var defVat by remember(dashboard.defaultVat) { mutableStateOf(dashboard.defaultVat) }
    var newPin by remember { mutableStateOf("") }
    var slots by remember { mutableStateOf<List<String>>(emptyList()) }
    var showWipeWarning by remember { mutableStateOf<Long?>(null) }

    val logoPicker = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val encoded = withContext(Dispatchers.IO) {
                runCatching {
                    val stream = context.contentResolver.openInputStream(uri) ?: return@runCatching null
                    val decoded = stream.use { BitmapFactory.decodeStream(it) } ?: return@runCatching null
                    val maxDim = max(decoded.width, decoded.height)
                    val scaled = if (maxDim > 512) {
                        val ratio = 512.0 / maxDim.toDouble()
                        Bitmap.createScaledBitmap(
                            decoded,
                            (decoded.width * ratio).toInt().coerceAtLeast(1),
                            (decoded.height * ratio).toInt().coerceAtLeast(1),
                            true,
                        )
                    } else {
                        decoded
                    }
                    val pngOut = ByteArrayOutputStream()
                    scaled.compress(Bitmap.CompressFormat.PNG, 100, pngOut)
                    val pngBytes = pngOut.toByteArray()
                    if (pngBytes.size in 1..262_144) {
                        "image/png" to Base64.encodeToString(pngBytes, Base64.NO_WRAP)
                    } else {
                        val jpgOut = ByteArrayOutputStream()
                        scaled.compress(Bitmap.CompressFormat.JPEG, 85, jpgOut)
                        val jpgBytes = jpgOut.toByteArray()
                        if (jpgBytes.size in 1..262_144) {
                            "image/jpeg" to Base64.encodeToString(jpgBytes, Base64.NO_WRAP)
                        } else {
                            null
                        }
                    }
                }.getOrNull()
            }
            if (encoded != null) {
                editLogoMime = encoded.first
                editLogoBase64 = encoded.second
                clearLogoPending = false
                onMessage(t("لوگو انتخاب شد — برای اعمال، ذخیره را بزنید.", "Logo selected — tap Save to apply."))
            } else {
                onMessage(t("تصویر نامعتبر است یا حجم آن بیش از ۲۵۶ کیلوبایت شد.", "Invalid image (SVG unsupported) or exceeds 256 KiB."))
            }
        }
    }

    LaunchedEffect(vaultBaseDir) {
        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.listBusinessSlots(vaultBaseDir) }
        if (res is BridgeResult.Ok) slots = res.data
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "branding_settings") {
            Surface(shape = RoundedCornerShape(18.dp), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, sem.cardBorder), modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(t("تنظیمات برند (نام و لوگو)", "Branding (Name & Logo)"), style = MaterialTheme.typography.titleSmall)
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        BrandLogoBadge(
                            logoBase64 = if (clearLogoPending) null else editLogoBase64,
                            brandName = editBrandName.ifBlank { dashboard.businessName },
                            size = 54.dp,
                            cornerRadius = 14.dp,
                        )
                        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedButton(onClick = { logoPicker.launch("image/*") }) {
                                    Icon(Icons.Rounded.Image, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text(t("انتخاب لوگو", "Pick Logo"))
                                }
                                if (!editLogoBase64.isNullOrBlank() && !clearLogoPending) {
                                    OutlinedButton(
                                        onClick = {
                                            editLogoMime = null
                                            editLogoBase64 = null
                                            clearLogoPending = true
                                        },
                                    ) {
                                        Text(t("حذف لوگو", "Clear Logo"))
                                    }
                                }
                            }
                            Text(
                                t("فقط PNG / JPEG / WebP (حداکثر ۲۵۶ کیلوبایت).", "PNG / JPEG / WebP only (max 256 KiB)."),
                                style = MaterialTheme.typography.labelSmall,
                                color = sem.textMuted,
                            )
                        }
                    }
                    OutlinedTextField(
                        value = editBrandName,
                        onValueChange = { editBrandName = it },
                        label = { Text(t("نام برند", "Brand Name")) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(
                        onClick = {
                            val cleanName = editBrandName.trim()
                            if (cleanName.isEmpty()) return@Button
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.updateBranding(
                                        brandName = cleanName,
                                        logoMime = if (clearLogoPending) null else editLogoMime,
                                        logoBase64 = if (clearLogoPending) null else editLogoBase64,
                                        clearLogo = clearLogoPending,
                                    )
                                }
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        val finalMime = if (clearLogoPending) null else editLogoMime
                                        val finalB64 = if (clearLogoPending) null else editLogoBase64
                                        onBrandingChanged(cleanName, finalMime, finalB64, null)
                                        clearLogoPending = false
                                        onMessage(t("برند به‌صورت محلی ذخیره شد.", "Branding saved locally."))
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        enabled = editBrandName.isNotBlank(),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(t("ذخیره محلی", "Save Locally"))
                    }
                    ToggleRow(
                        t("اعمال به‌عنوان برند کل سرور (در غیر این صورت فقط کسب‌وکار)", "Apply as server-wide brand (vs business only)"),
                        pushInstanceWide,
                    ) { pushInstanceWide = !pushInstanceWide }
                    OutlinedButton(
                        onClick = {
                            val cleanName = editBrandName.trim()
                            if (cleanName.isEmpty() || syncServerUrl.isBlank() || (syncBearerToken.isBlank() && !dashboard.serverLoggedIn)) return@OutlinedButton
                            savingBrandRemote = true
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.pushRemoteBranding(
                                        serverUrl = syncServerUrl.trim(),
                                        accessToken = syncBearerToken.trim(),
                                        brandName = cleanName,
                                        logoMime = if (clearLogoPending) null else editLogoMime,
                                        logoBase64 = if (clearLogoPending) null else editLogoBase64,
                                        clearLogo = clearLogoPending,
                                        instanceWide = pushInstanceWide,
                                    )
                                }
                                savingBrandRemote = false
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        onBrandingChanged(res.data.brandName, res.data.logoMime, res.data.logoBase64, res.data.serverUrl)
                                        clearLogoPending = false
                                        onMessage(t("برند روی سرور ذخیره شد.", "Branding saved to server."))
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        enabled = !savingBrandRemote && editBrandName.isNotBlank() && syncServerUrl.isNotBlank() && (syncBearerToken.isNotBlank() || dashboard.serverLoggedIn),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(if (savingBrandRemote) t("در حال ارسال…", "Saving…") else t("ذخیره روی سرور", "Save to Server"))
                    }
                }
            }
        }

        item(key = "biz_settings") {
            Surface(shape = RoundedCornerShape(18.dp), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, sem.cardBorder), modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(t("تنظیمات کسب‌وکار", "Business Preferences"), style = MaterialTheme.typography.titleSmall)
                    OutlinedTextField(value = bName, onValueChange = { bName = it }, label = { Text(t("نام کسب‌وکار", "Business Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(value = defVat, onValueChange = { defVat = it }, label = { Text(t("درصد پیش‌فرض مالیات %", "Default VAT %")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth())
                    Button(
                        onClick = {
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.updateSettings(bName.trim(), if (isToman) "toman" else "rial", Formatters.toAsciiDigits(defVat))
                                }
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        onMessage(t("تنظیمات ذخیره شد.", "Settings saved."))
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(t("ذخیره تنظیمات", "Save Settings"))
                    }
                    ToggleRow(t("تم تاریک", "Dark Mode"), darkTheme, onToggleTheme)
                    ToggleRow(t("نمایش به تومان (به جای ریال)", "Display in Toman (vs Rial)"), isToman, onToggleUnit)
                    ToggleRow(t("زبان فارسی (راست‌به‌چپ)", "Persian Language (RTL)"), isPersian, onToggleLang)
                }
            }
        }

        item(key = "security_pin") {
            Surface(shape = RoundedCornerShape(18.dp), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, sem.cardBorder), modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Icon(Icons.Rounded.Security, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                        Text(t("امنیت خزانه، رمز PIN و اثر انگشت", "PIN & Biometric Lock"), style = MaterialTheme.typography.titleSmall)
                    }
                    Text(
                        if (canBiometric) t("احراز هویت بیومتریک (اثر انگشت/چهره) روی این دستگاه در دسترس است.", "Biometric unlock is available on this device.")
                        else t("سنسور بیومتریک پیکربندی نشده؛ از رمز عددی Argon2id استفاده کنید.", "No biometric sensor enrolled; Argon2id PIN protects the vault."),
                        style = MaterialTheme.typography.bodySmall,
                        color = sem.textMuted,
                    )
                    OutlinedTextField(
                        value = newPin,
                        onValueChange = { newPin = it.filter { c -> c.isDigit() }.take(6) },
                        label = { Text(t("تنظیم رمز ۴ تا ۶ رقمی جدید", "New 4-6 Digit PIN")) },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = {
                                scope.launch {
                                    val res = withContext(Dispatchers.IO) { HesabixNativeBridge.setPin(newPin) }
                                    when (res) {
                                        is BridgeResult.Ok -> {
                                            newPin = ""
                                            onMessage(t("رمز PIN با Argon2id ذخیره و قفل فعال شد.", "PIN saved with Argon2id & locked."))
                                            onRefresh()
                                        }
                                        is BridgeResult.Err -> onMessage(res.message)
                                    }
                                }
                            },
                            enabled = newPin.length in 4..6,
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Rounded.Lock, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(t("تنظیم و قفل", "Set & Lock"))
                        }
                        if (dashboard.pinSet) {
                            OutlinedButton(
                                onClick = {
                                    scope.launch {
                                        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.clearPin() }
                                        if (res is BridgeResult.Ok) {
                                            onMessage(t("قفل PIN غیرفعال شد.", "PIN cleared."))
                                            onRefresh()
                                        }
                                    }
                                },
                                modifier = Modifier.weight(1f),
                            ) {
                                Text(t("حذف PIN", "Clear PIN"))
                            }
                        }
                    }
                }
            }
        }

        if (slots.isNotEmpty()) {
            item(key = "slots") {
                Surface(shape = RoundedCornerShape(18.dp), color = MaterialTheme.colorScheme.surface, border = BorderStroke(1.dp, sem.cardBorder), modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(t("کسب‌وکارهای ذخیره شده روی دستگاه", "Workspaces on Device"), style = MaterialTheme.typography.titleSmall)
                        slots.forEach { s ->
                            Text("• $s" + if (s == dashboard.businessSlot) "  (${t("فعال", "active")})" else "", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        }

        item(key = "logout") {
            OutlinedButton(
                onClick = {
                    scope.launch {
                        val check = withContext(Dispatchers.IO) { HesabixNativeBridge.checkLogout() }
                        when (check) {
                            is BridgeResult.Ok -> {
                                if (check.data.safe) {
                                    withContext(Dispatchers.IO) { HesabixNativeBridge.wipeVault() }
                                    onLoggedOut()
                                } else {
                                    showWipeWarning = check.data.pendingOps
                                }
                            }
                            is BridgeResult.Err -> onMessage(check.message)
                        }
                    }
                },
                colors = ButtonDefaults.outlinedButtonColors(contentColor = sem.negative),
                border = BorderStroke(1.dp, sem.negative.copy(alpha = 0.5f)),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Icon(Icons.Rounded.Logout, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text(t("خروج امن و پاک‌سازی خزانه محلی", "Safe Logout & Wipe Local Vault"))
            }
        }
    }

    showWipeWarning?.let { pending ->
        AlertDialog(
            onDismissRequest = { showWipeWarning = null },
            title = { Text(t("هشدار اسناد همگام‌نشده", "Unsynced Operations Warning")) },
            text = {
                Text(
                    t(
                        "$pending عملیات آفلاین هنوز با سرور همگام نشده‌اند. با خروج و پاک‌سازی خزانه، این تغییرات حذف می‌شوند.",
                        "$pending offline operations have not synced yet. Wiping the vault deletes them.",
                    ),
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        showWipeWarning = null
                        scope.launch {
                            withContext(Dispatchers.IO) { HesabixNativeBridge.wipeVault() }
                            onLoggedOut()
                        }
                    },
                ) {
                    Text(t("حذف و خروج", "Wipe & Exit"), color = sem.negative)
                }
            },
            dismissButton = {
                TextButton(onClick = { showWipeWarning = null }) {
                    Text(t("انصراف", "Cancel"))
                }
            },
        )
    }
}

@Composable
private fun ToggleRow(label: String, checked: Boolean, onToggle: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium)
        Switch(checked = checked, onCheckedChange = { onToggle() })
    }
}

@Composable
private fun ParityRoadmapSubScreen(isPersian: Boolean) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    val groups = listOf(
        Triple(t("هسته Wave 1 (۴۹ از ۴۹ روتر فعال در Rust + PG16 + SQLCipher + Android)", "Wave 1 Core (49/49 Live)"), true, t("تمامی ۴۹ روتر هسته و ۱۸ ماژول تکمیلی: اشخاص، گروه‌ها، کالا/خدمات، ویژگی‌ها/واریانت‌ها/باندل/سریال، انبار/مکان‌ها، لیست قیمت، ۷ نوع فاکتور، بانک/صندوق/تنخواه، وام و اقساط، چک صیادی، هزینه/درآمد کالا، دستیار پیامک بانکی، سند دوبل، پروژه‌ها، شرح پرتکرار، قالب گزارش امن، دعوت اعضا و RBAC، تراز افتتاحیه، رزرو کد سند، تنظیمات جدول، لاگ فعالیت و همگام‌سازی آفلاین.", "All 49 core routers including all 18 extended routers: Persons, Groups, Products, Attributes/Variants/Bundles/Serials, Warehouses/Bins, Price Lists, 7 Invoice Kinds, Bank/Cash/Petty, Loans & Installments, Sayad Checks, Goods Expense/Income, Offline Bank SMS Parser, Double-Entry Journal, Projects, Frequent Descriptions, Safe Report Templates, Invites & RBAC, Opening Balances, Code Reservations, Table Presets, Activity Logs & Offline Sync.")),
        Triple(t("Wave 3: مالیات، سامانه مودیان، تسعیر ارز و تولید/BOM (۱۴ از ۱۴)", "Wave 3: Moadian Tax, FX & Production/BOM (14/14 Live)"), true, t("۱۴ روتر فعال: واحدها/انواع/کدهای مالیاتی، سامانه مودیان (TaxID با Verhoeff)، استعلام زحل، نرخ ارز و تسعیر پایان دوره با سند تراز، BOM و سفارش تولید، برچسب بارکد SVG Code39 و صف کارهای پس‌زمینه.", "14 live routers: Tax units/types/product codes, Moadian e-invoicing (Verhoeff TaxID), Zohal inquiry, FX rates & period-end revaluation, BOM/production orders, Code39 SVG barcode labels & background jobs.")),
        Triple(t("Wave 4: CRM، حقوق و دستمزد، دارایی ثابت و اتوماسیون اداری (۱۳ از ۱۳)", "Wave 4: CRM, Payroll, Fixed Assets & Classified OA (13/13 Live)"), true, t("۱۳ روتر فعال: CRM (سرنخ/فعالیت/پایپ‌لاین/معامله)، باشگاه مشتریان، گارانتی، پخش/ویزیت، تعمیرات، تدارکات/RFQ عمومی، دارایی ثابت و استهلاک، مراکز کار، حقوق و دستمزد ایران (۷/۲۰/۳٪ بیمه و مالیات پلکانی)، اتوماسیون اداری طبقه‌بندی‌شده (allow_sink) و مارکت‌پلیس.", "13 live routers: CRM leads/activities/pipelines/deals, customer club, warranty, distribution routes/visits, repair shop, procurement/RFQs, fixed assets & depreciation, work centers, Iranian payroll (7/20/3% SSO + progressive tax), classified OA (allow_sink) & marketplace.")),
        Triple(t("Wave 5: یکپارچه‌سازی، پرداخت، بکاپ، گردش کار و HScript (۳۱ از ۳۱)", "Wave 5: Integrations, Gateways, Backups, Workflows & HScript (31/31 Live)"), true, t("۳۱ روتر فعال: تلگرام/بله/باسلام/ووکامرس/پینگ، تلفن گویا/SSE، اعلانات/SSE، ۵ درگاه پرداخت ایرانی (زرین‌پال، زیبال، آیدی‌پی، دیجی‌پی، ایران‌درگاه)، کیف پول/اعتبار/صفحه پرداخت، بکاپ فشرده gzip با SHA-256، ذخیره‌سازی، گردش کار، گزارش‌ساز سندباکس‌شده HScript و لینک اشتراک امن.", "31 live routers: Telegram/Bale/Basalam/WooCommerce/ping, telephony/SSE, notifications/SSE, 5 Iranian payment gateways, wallet/credit/pay pages, gzip+SHA-256 backups, storage, workflows, sandboxed HScript reports & share links.")),
        Triple(t("Wave 6: پشتیبانی، AI/MCP/صوت و کنسول سوپرادمین (۶۶ از ۶۶)", "Wave 6: Support, AI/MCP/Voice & Superadmin Console (66/66 Live)"), true, t("۶۶ روتر فعال: تیکتینگ پشتیبانی (۱۱)، دستیار هوشمند، صوت و MCP مقفل به تنانت با گیت طبقه‌بندی allow_sink (۱۷) و کنسول کامل مدیر سیستم با مانیتورینگ زنده حافظه و سوآپ (۳۸).", "66 live routers: Support ticketing (11), local AI/voice & tenant-pinned MCP with allow_sink classification gate (17), and full superadmin console with live RAM/swap host telemetry (38).")),
    )

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Surface(
                shape = RoundedCornerShape(16.dp),
                color = MaterialTheme.colorScheme.primaryContainer,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    text = t(
                        "گزارش شفاف از کل ۱۷۳ روتر سورس اصلی hesabix/arc و ۱۹۵ صفحه UI — هیچ قابلیتی پنهان یا حذف نشده است. جزئیات کامل در docs/PARITY_AUDIT.md ثبت شده است.",
                        "Honest coverage map across all 173 upstream hesabix/arc routers and 195 UI pages. Full line-by-line tracking lives in docs/PARITY_AUDIT.md.",
                    ),
                    modifier = Modifier.padding(14.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                )
            }
        }
        items(groups) { (title, done, desc) ->
            Surface(
                shape = RoundedCornerShape(16.dp),
                color = MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.dp, if (done) sem.positive.copy(alpha = 0.5f) else sem.cardBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(title, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                        StatusPill(
                            label = if (done) t("انجام‌شده", "LIVE") else t("نقشه راه", "PLANNED"),
                            containerColor = if (done) sem.positiveContainer else sem.warningContainer,
                            contentColor = if (done) sem.positive else sem.warning,
                        )
                    }
                    Text(desc, style = MaterialTheme.typography.bodySmall, color = sem.textMuted)
                }
            }
        }
    }
}
