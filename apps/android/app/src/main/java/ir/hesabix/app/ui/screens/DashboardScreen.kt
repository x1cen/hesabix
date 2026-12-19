package ir.hesabix.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AccountBalance
import androidx.compose.material.icons.rounded.Assessment
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Inventory2
import androidx.compose.material.icons.rounded.MenuBook
import androidx.compose.material.icons.rounded.PointOfSale
import androidx.compose.material.icons.rounded.ReceiptLong
import androidx.compose.material.icons.rounded.Sms
import androidx.compose.material.icons.rounded.SwapHoriz
import androidx.compose.material.icons.rounded.TrendingDown
import androidx.compose.material.icons.rounded.TrendingUp
import androidx.compose.material.icons.rounded.Warehouse
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.ui.components.AlertStripCard
import ir.hesabix.app.ui.components.EmptyStateView
import ir.hesabix.app.ui.components.HeroBalanceCard
import ir.hesabix.app.ui.components.MetricTile
import ir.hesabix.app.ui.components.QuickActionGrid
import ir.hesabix.app.ui.components.QuickActionItem
import ir.hesabix.app.ui.components.SalesExpenseBarChart
import ir.hesabix.app.ui.components.SectionHeader
import ir.hesabix.app.ui.components.StatusPill
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters

@Composable
fun DashboardScreen(
    isPersian: Boolean,
    isToman: Boolean,
    isOnline: Boolean,
    isSyncing: Boolean,
    dashboard: FullDashboard,
    onToggleUnit: () -> Unit,
    onSyncNow: () -> Unit,
    onQuickAction: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val context = LocalContext.current
    var hideBalance by remember { mutableStateOf(false) }
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    val quickActions = listOf(
        QuickActionItem(t("فاکتور فروش", "Sale"), Icons.Rounded.PointOfSale, sem.positive, sem.positiveContainer) { onQuickAction("pos") },
        QuickActionItem(t("دریافت/پرداخت", "Pay"), Icons.Rounded.SwapHoriz, sem.info, sem.infoContainer) { onQuickAction("treasury_entry") },
        QuickActionItem(t("ثبت هزینه", "Expense"), Icons.Rounded.TrendingDown, sem.negative, sem.negativeContainer) { onQuickAction("expense") },
        QuickActionItem(t("چک صیادی", "Checks"), Icons.Rounded.ReceiptLong, sem.warning, sem.warningContainer) { onQuickAction("checks") },
        QuickActionItem(t("پیامک بانکی", "SMS"), Icons.Rounded.Sms, MaterialTheme.colorScheme.primary, MaterialTheme.colorScheme.primaryContainer) { onQuickAction("sms") },
        QuickActionItem(t("انبار", "Stock"), Icons.Rounded.Warehouse, sem.info, sem.infoContainer) { onQuickAction("warehouse") },
        QuickActionItem(t("سند دستی", "Journal"), Icons.Rounded.MenuBook, MaterialTheme.colorScheme.primary, MaterialTheme.colorScheme.primaryContainer) { onQuickAction("journal") },
        QuickActionItem(t("گزارش‌ها", "Reports"), Icons.Rounded.Assessment, sem.positive, sem.positiveContainer) { onQuickAction("reports") },
    )

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "hero") {
            HeroBalanceCard(
                totalLiquidity = dashboard.kpis.totalLiquidity,
                todaySales = dashboard.kpis.todaySales,
                todayExpenses = dashboard.kpis.todayExpenses,
                pendingOps = dashboard.pendingOps,
                isOnline = isOnline,
                isSyncing = isSyncing,
                isToman = isToman,
                isPersian = isPersian,
                hideBalance = hideBalance,
                onToggleHide = { hideBalance = !hideBalance },
                onToggleUnit = onToggleUnit,
                onSyncClick = onSyncNow,
            )
        }

        if (dashboard.kpis.checksOverdue > 0 || dashboard.kpis.checksDueSoon > 0) {
            item(key = "alert_checks") {
                AlertStripCard(
                    text = t(
                        "${Formatters.toPersianDigits(dashboard.kpis.checksDueSoon.toString())} چک نزدیک سررسید (${Formatters.toPersianDigits(dashboard.kpis.checksOverdue.toString())} سررسید گذشته)",
                        "${dashboard.kpis.checksDueSoon} checks due soon (${dashboard.kpis.checksOverdue} overdue)",
                    ),
                    tint = if (dashboard.kpis.checksOverdue > 0) sem.negative else sem.warning,
                    container = if (dashboard.kpis.checksOverdue > 0) sem.negativeContainer else sem.warningContainer,
                    onClick = { onQuickAction("checks") },
                )
            }
        }

        if (dashboard.kpis.lowStockCount > 0) {
            item(key = "alert_stock") {
                AlertStripCard(
                    text = t(
                        "${Formatters.toPersianDigits(dashboard.kpis.lowStockCount.toString())} کالا به حداقل موجودی رسیده‌اند",
                        "${dashboard.kpis.lowStockCount} items at or below minimum stock",
                    ),
                    tint = sem.warning,
                    container = sem.warningContainer,
                    icon = Icons.Rounded.Inventory2,
                    onClick = { onQuickAction("warehouse") },
                )
            }
        }

        if (dashboard.openConflicts > 0) {
            item(key = "alert_conflicts") {
                AlertStripCard(
                    text = t(
                        "${Formatters.toPersianDigits(dashboard.openConflicts.toString())} تعارض همگام‌سازی نیاز به بررسی دارد",
                        "${dashboard.openConflicts} sync conflicts need review",
                    ),
                    tint = sem.negative,
                    container = sem.negativeContainer,
                    onClick = { onQuickAction("sync") },
                )
            }
        }

        item(key = "quick_actions") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SectionHeader(title = t("دسترسی سریع", "Quick Actions"))
                QuickActionGrid(quickActions)
            }
        }

        item(key = "kpi_row") {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                MetricTile(
                    label = t("طلب از اشخاص", "Receivables"),
                    value = Formatters.formatMoney(dashboard.kpis.receivables, isToman, isPersian),
                    accent = sem.positive,
                    icon = Icons.Rounded.TrendingUp,
                    modifier = Modifier.weight(1f),
                )
                MetricTile(
                    label = t("بدهی به اشخاص", "Payables"),
                    value = Formatters.formatMoney(dashboard.kpis.payables, isToman, isPersian),
                    accent = sem.negative,
                    icon = Icons.Rounded.TrendingDown,
                    modifier = Modifier.weight(1f),
                )
            }
        }

        item(key = "kpi_row_2") {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                MetricTile(
                    label = t("سود خالص دوره", "Net Profit"),
                    value = Formatters.formatMoney(dashboard.kpis.netProfit, isToman, isPersian),
                    accent = MaterialTheme.colorScheme.primary,
                    icon = Icons.Rounded.AccountBalance,
                    modifier = Modifier.weight(1f),
                )
                MetricTile(
                    label = t("مجموع فروش", "Total Sales"),
                    value = Formatters.formatMoney(dashboard.kpis.totalSales, isToman, isPersian),
                    accent = sem.info,
                    icon = Icons.Rounded.PointOfSale,
                    modifier = Modifier.weight(1f),
                )
            }
        }

        item(key = "chart") {
            SalesExpenseBarChart(points = dashboard.chart7d, isPersian = isPersian)
        }

        item(key = "recent_header") {
            SectionHeader(
                title = t("آخرین اسناد و فاکتورها", "Recent Documents"),
                actionLabel = t("ثبت فاکتور", "New Sale"),
                onAction = { onQuickAction("pos") },
            )
        }

        if (dashboard.recentDocuments.isEmpty()) {
            item(key = "recent_empty") {
                EmptyStateView(
                    icon = Icons.Rounded.Description,
                    title = t("هنوز سندی ثبت نشده است", "No documents yet"),
                    subtitle = t("اولین فاکتور فروش یا هزینه را با یک لمس ثبت کنید.", "Create your first invoice or expense in seconds."),
                    actionLabel = t("ثبت فاکتور فروش", "Create Invoice"),
                    onAction = { onQuickAction("pos") },
                )
            }
        } else {
            items(dashboard.recentDocuments.take(15), key = { it.id }) { doc ->
                val isOffline = doc.provisionalCode != null && doc.code == null
                val badge = doc.code ?: doc.provisionalCode ?: doc.id.take(8)
                Surface(
                    onClick = {
                        val share = "${t("سند حسابیکس", "Hesabix Document")}\n" +
                            "${t("نوع", "Type")}: ${Formatters.invoiceKindLabel(doc.documentType, isPersian)}\n" +
                            "${t("کد", "Code")}: $badge\n" +
                            "${t("تاریخ", "Date")}: ${doc.jalaliDate}\n" +
                            "${t("مبلغ", "Amount")}: ${Formatters.formatMoney(doc.totalDisplay, isToman, isPersian)}"
                        Formatters.shareText(context, t("اشتراک سند", "Share Document"), share)
                    },
                    shape = RoundedCornerShape(16.dp),
                    color = MaterialTheme.colorScheme.surface,
                    border = BorderStroke(1.dp, sem.cardBorder),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(14.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier.weight(1f),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(40.dp)
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(sem.cardElevated),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    Icons.Rounded.Description,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.primary,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(
                                    text = doc.description?.takeIf { it.isNotBlank() }
                                        ?: Formatters.invoiceKindLabel(doc.documentType, isPersian),
                                    style = MaterialTheme.typography.titleSmall,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                                        Text(
                                            text = badge,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = sem.textMuted,
                                        )
                                    }
                                    Text(
                                        text = if (isPersian) Formatters.toPersianDigits(doc.jalaliDate) else doc.documentDate,
                                        style = MaterialTheme.typography.labelSmall,
                                        color = sem.textMuted,
                                    )
                                }
                            }
                        }

                        Column(
                            horizontalAlignment = Alignment.End,
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                text = Formatters.formatMoney(doc.totalDisplay, isToman, isPersian),
                                style = MaterialTheme.typography.titleSmall,
                                color = MaterialTheme.colorScheme.onSurface,
                            )
                            StatusPill(
                                label = if (isOffline) t("آفلاین موقت", "OFFLINE") else t("همگام", "Synced"),
                                containerColor = if (isOffline) sem.warningContainer else sem.positiveContainer,
                                contentColor = if (isOffline) sem.warning else sem.positive,
                            )
                        }
                    }
                }
            }
        }
    }
}
