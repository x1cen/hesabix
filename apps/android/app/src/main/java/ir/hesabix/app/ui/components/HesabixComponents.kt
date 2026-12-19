package ir.hesabix.app.ui.components

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AccountBalanceWallet
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Backspace
import androidx.compose.material.icons.rounded.CalendarMonth
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.CloudDone
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.Fingerprint
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Remove
import androidx.compose.material.icons.rounded.Sync
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material.icons.rounded.WarningAmber
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.ChartDayPoint
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.JalaliDateInfo
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.math.BigDecimal

private val JALALI_MONTHS = listOf(
    "فروردین", "اردیبهشت", "خرداد", "تیر", "مرداد", "شهریور",
    "مهر", "آبان", "آذر", "دی", "بهمن", "اسفند",
)

@Composable
fun MoneyText(
    rawRial: String,
    isToman: Boolean,
    isPersian: Boolean,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    showUnit: Boolean = true,
    style: androidx.compose.ui.text.TextStyle = MaterialTheme.typography.titleMedium,
) {
    CompositionLocalProvider(LocalLayoutDirection provides if (isPersian) LayoutDirection.Rtl else LayoutDirection.Ltr) {
        Text(
            text = Formatters.formatMoney(rawRial, isToman, isPersian, showUnit),
            style = style,
            color = color,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = modifier,
        )
    }
}

@Composable
fun StatusPill(
    label: String,
    containerColor: Color,
    contentColor: Color,
    icon: ImageVector? = null,
    onClick: (() -> Unit)? = null,
) {
    val baseMod = Modifier
        .clip(RoundedCornerShape(50))
        .background(containerColor)
        .let { if (onClick != null) it.clickable(onClick = onClick) else it }
        .padding(horizontal = 10.dp, vertical = 5.dp)

    Row(
        modifier = baseMod,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (icon != null) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = contentColor,
                modifier = Modifier.size(14.dp),
            )
        }
        Text(
            text = label,
            style = MaterialTheme.typography.labelSmall,
            color = contentColor,
            maxLines = 1,
        )
    }
}

@Composable
fun SectionHeader(
    title: String,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 6.dp, bottom = 2.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onBackground,
        )
        if (actionLabel != null && onAction != null) {
            TextButton(onClick = onAction, contentPadding = PaddingValues(horizontal = 8.dp)) {
                Text(text = actionLabel, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

@Composable
fun HeroBalanceCard(
    totalLiquidity: String,
    todaySales: String,
    todayExpenses: String,
    pendingOps: Long,
    isOnline: Boolean,
    isSyncing: Boolean,
    isToman: Boolean,
    isPersian: Boolean,
    hideBalance: Boolean,
    onToggleHide: () -> Unit,
    onToggleUnit: () -> Unit,
    onSyncClick: () -> Unit,
) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    val gradient = Brush.linearGradient(
        colors = listOf(sem.heroStart, sem.heroMid, sem.heroEnd),
    )

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(24.dp),
        elevation = CardDefaults.cardElevation(defaultElevation = 4.dp),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .background(gradient)
                .padding(20.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.AccountBalanceWallet,
                            contentDescription = null,
                            tint = Color(0xFF99F6E4),
                            modifier = Modifier.size(18.dp),
                        )
                        Text(
                            text = t("موجودی کل نقدینگی", "Total Liquidity"),
                            style = MaterialTheme.typography.labelLarge,
                            color = Color(0xFFCBD5E1),
                        )
                    }

                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        StatusPill(
                            label = if (isToman) t("تومان", "IRT") else t("ریال", "IRR"),
                            containerColor = Color.White.copy(alpha = 0.14f),
                            contentColor = Color.White,
                            onClick = onToggleUnit,
                        )
                        val syncLabel = when {
                            isSyncing -> t("همگام‌سازی…", "Syncing…")
                            isOnline && pendingOps == 0L -> t("به‌روز", "Synced")
                            pendingOps > 0L -> t("$pendingOps در صف", "$pendingOps queued")
                            else -> t("آفلاین", "Offline")
                        }
                        val syncIcon = when {
                            isSyncing -> Icons.Rounded.Sync
                            isOnline && pendingOps == 0L -> Icons.Rounded.CloudDone
                            else -> Icons.Rounded.CloudOff
                        }
                        StatusPill(
                            label = syncLabel,
                            containerColor = if (isOnline) {
                                Color(0xFF10B981).copy(alpha = 0.25f)
                            } else {
                                Color(0xFFF59E0B).copy(alpha = 0.28f)
                            },
                            contentColor = Color.White,
                            icon = syncIcon,
                            onClick = onSyncClick,
                        )
                    }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (hideBalance) {
                        Text(
                            text = "•••••••••",
                            style = MaterialTheme.typography.headlineLarge,
                            color = Color.White,
                        )
                    } else {
                        MoneyText(
                            rawRial = totalLiquidity,
                            isToman = isToman,
                            isPersian = isPersian,
                            color = Color.White,
                            style = MaterialTheme.typography.headlineLarge,
                        )
                    }
                    IconButton(onClick = onToggleHide) {
                        Icon(
                            imageVector = if (hideBalance) Icons.Rounded.Visibility else Icons.Rounded.VisibilityOff,
                            contentDescription = t("نمایش/مخفی کردن موجودی", "Toggle balance visibility"),
                            tint = Color.White.copy(alpha = 0.85f),
                        )
                    }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    HeroMiniStat(
                        icon = Icons.Rounded.ArrowUpward,
                        tint = Color(0xFF6EE7B7),
                        label = t("فروش امروز", "Today Sales"),
                        value = if (hideBalance) "•••" else Formatters.formatMoney(todaySales, isToman, isPersian),
                        modifier = Modifier.weight(1f),
                    )
                    HeroMiniStat(
                        icon = Icons.Rounded.ArrowDownward,
                        tint = Color(0xFFFDA4AF),
                        label = t("هزینه / خرید امروز", "Today Outflow"),
                        value = if (hideBalance) "•••" else Formatters.formatMoney(todayExpenses, isToman, isPersian),
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun HeroMiniStat(
    icon: ImageVector,
    tint: Color,
    label: String,
    value: String,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .background(Color.White.copy(alpha = 0.10f))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            modifier = Modifier
                .size(30.dp)
                .clip(CircleShape)
                .background(tint.copy(alpha = 0.2f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(imageVector = icon, contentDescription = null, tint = tint, modifier = Modifier.size(16.dp))
        }
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = label,
                style = MaterialTheme.typography.labelSmall,
                color = Color(0xFFCBD5E1),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = value,
                style = MaterialTheme.typography.labelLarge,
                color = Color.White,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

data class QuickActionItem(
    val title: String,
    val icon: ImageVector,
    val tint: Color,
    val container: Color,
    val onClick: () -> Unit,
)

@Composable
fun QuickActionGrid(actions: List<QuickActionItem>) {
    val sem = LocalHesabixColors.current
    val rows = actions.chunked(4)
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (rowItems in rows) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (item in rowItems) {
                    Surface(
                        onClick = item.onClick,
                        modifier = Modifier.weight(1f),
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, sem.cardBorder),
                    ) {
                        Column(
                            modifier = Modifier
                                .padding(horizontal = 6.dp, vertical = 12.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(40.dp)
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(item.container),
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(
                                    imageVector = item.icon,
                                    contentDescription = item.title,
                                    tint = item.tint,
                                    modifier = Modifier.size(22.dp),
                                )
                            }
                            Text(
                                text = item.title,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurface,
                                textAlign = TextAlign.Center,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun MetricTile(
    label: String,
    value: String,
    accent: Color,
    icon: ImageVector,
    modifier: Modifier = Modifier,
) {
    val sem = LocalHesabixColors.current
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, sem.cardBorder),
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelMedium,
                    color = sem.textMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = accent,
                    modifier = Modifier.size(18.dp),
                )
            }
            Text(
                text = value,
                style = MaterialTheme.typography.titleMedium,
                color = accent,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
fun AlertStripCard(
    text: String,
    tint: Color,
    container: Color,
    icon: ImageVector = Icons.Rounded.WarningAmber,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(14.dp),
        color = container,
        border = BorderStroke(1.dp, tint.copy(alpha = 0.35f)),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(imageVector = icon, contentDescription = null, tint = tint, modifier = Modifier.size(18.dp))
            Text(
                text = text,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.weight(1f),
            )
            Icon(
                imageVector = Icons.Rounded.ChevronLeft,
                contentDescription = null,
                tint = tint,
                modifier = Modifier.size(18.dp),
            )
        }
    }
}

@Composable
fun SalesExpenseBarChart(
    points: List<ChartDayPoint>,
    isPersian: Boolean,
) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    var animateTarget by remember { mutableStateOf(false) }
    LaunchedEffect(points) { animateTarget = true }
    val progress by animateFloatAsState(
        targetValue = if (animateTarget) 1f else 0f,
        animationSpec = tween(durationMillis = 550),
        label = "chartProgress",
    )

    // Use BigDecimal to compute ratios accurately, converting only normalized 0..1 ratios for Canvas pixels.
    val salesList = points.map { Formatters.parseBigDecimalOrZero(it.sales) }
    val expList = points.map { Formatters.parseBigDecimalOrZero(it.expenses) }
    val maxVal = (salesList + expList).maxOrNull()?.takeIf { it > BigDecimal.ZERO } ?: BigDecimal.ONE

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, sem.cardBorder),
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = t("روند ۷ روز گذشته", "7-Day Cashflow Trend"),
                    style = MaterialTheme.typography.titleSmall,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    ChartLegendDot(color = sem.positive, label = t("فروش", "Sales"))
                    ChartLegendDot(color = sem.negative, label = t("هزینه/خرید", "Expense"))
                }
            }

            val gridColor = sem.cardBorder
            val salesColor = sem.positive
            val expColor = sem.negative

            Canvas(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(132.dp),
            ) {
                val h = size.height
                val w = size.width
                for (i in 0..3) {
                    val y = h * (i / 3f)
                    drawLine(
                        color = gridColor.copy(alpha = 0.6f),
                        start = Offset(0f, y),
                        end = Offset(w, y),
                        strokeWidth = 1.dp.toPx(),
                    )
                }
                if (points.isNotEmpty()) {
                    val slotW = w / points.size.toFloat()
                    val barW = (slotW * 0.24f).coerceAtMost(14.dp.toPx())
                    val gap = 3.dp.toPx()
                    points.indices.forEach { idx ->
                        val sRatio = salesList[idx]
                            .divide(maxVal, 4, java.math.RoundingMode.HALF_UP)
                            .toFloat()
                            .coerceIn(0f, 1f)
                        val eRatio = expList[idx]
                            .divide(maxVal, 4, java.math.RoundingMode.HALF_UP)
                            .toFloat()
                            .coerceIn(0f, 1f)
                        val cx = slotW * idx + slotW / 2f

                        val sHeight = (sRatio * (h - 6.dp.toPx()) * progress).coerceAtLeast(3.dp.toPx())
                        drawRoundRect(
                            color = salesColor,
                            topLeft = Offset(cx - barW - gap / 2f, h - sHeight),
                            size = Size(barW, sHeight),
                            cornerRadius = CornerRadius(4.dp.toPx(), 4.dp.toPx()),
                        )

                        val eHeight = (eRatio * (h - 6.dp.toPx()) * progress).coerceAtLeast(3.dp.toPx())
                        drawRoundRect(
                            color = expColor,
                            topLeft = Offset(cx + gap / 2f, h - eHeight),
                            size = Size(barW, eHeight),
                            cornerRadius = CornerRadius(4.dp.toPx(), 4.dp.toPx()),
                        )
                    }
                }
            }

            Row(modifier = Modifier.fillMaxWidth()) {
                for (pt in points) {
                    Text(
                        text = if (isPersian) Formatters.toPersianDigits(pt.label.substringBefore(' ')) else pt.isoDate.takeLast(2),
                        style = MaterialTheme.typography.labelSmall,
                        color = sem.textMuted,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun ChartLegendDot(color: Color, label: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Box(
            modifier = Modifier
                .size(8.dp)
                .clip(CircleShape)
                .background(color),
        )
        Text(text = label, style = MaterialTheme.typography.labelSmall, color = LocalHesabixColors.current.textMuted)
    }
}

@Composable
fun EmptyStateView(
    icon: ImageVector,
    title: String,
    subtitle: String,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val sem = LocalHesabixColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 28.dp, horizontal = 20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .size(56.dp)
                .clip(CircleShape)
                .background(sem.cardElevated),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.primary,
                modifier = Modifier.size(28.dp),
            )
        }
        Text(text = title, style = MaterialTheme.typography.titleSmall, textAlign = TextAlign.Center)
        Text(
            text = subtitle,
            style = MaterialTheme.typography.bodySmall,
            color = sem.textMuted,
            textAlign = TextAlign.Center,
        )
        if (actionLabel != null && onAction != null) {
            OutlinedButton(onClick = onAction) {
                Text(actionLabel)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun JalaliDatePickerSheet(
    isPersian: Boolean,
    initialIsoDate: String,
    onDismiss: () -> Unit,
    onPicked: (JalaliDateInfo) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()

    var year by remember { mutableIntStateOf(1405) }
    var month by remember { mutableIntStateOf(9) }
    var day by remember { mutableIntStateOf(28) }
    var preview by remember { mutableStateOf<JalaliDateInfo?>(null) }

    LaunchedEffect(initialIsoDate) {
        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.convertJalali(isoDate = initialIsoDate) }
        if (res is BridgeResult.Ok) {
            year = res.data.year
            month = res.data.month
            day = res.data.day
            preview = res.data
        }
    }

    fun syncPreview(y: Int, m: Int, d: Int) {
        scope.launch {
            val res = withContext(Dispatchers.IO) {
                HesabixNativeBridge.convertJalali(year = y, month = m, day = d)
            }
            if (res is BridgeResult.Ok) {
                year = res.data.year
                month = res.data.month
                day = res.data.day
                preview = res.data
            }
        }
    }

    fun applyOffsetDays(offset: Long) {
        val iso = Formatters.isoDateWithOffset(offset.toInt())
        scope.launch {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.convertJalali(isoDate = iso) }
            if (res is BridgeResult.Ok) {
                onPicked(res.data)
            }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Icon(Icons.Rounded.CalendarMonth, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                Text(t("انتخاب تاریخ شمسی", "Select Jalali Date"), style = MaterialTheme.typography.titleMedium)
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                FilterChip(selected = false, onClick = { applyOffsetDays(0) }, label = { Text(t("امروز", "Today")) })
                FilterChip(selected = false, onClick = { applyOffsetDays(-1) }, label = { Text(t("دیروز", "Yesterday")) })
                FilterChip(selected = false, onClick = { applyOffsetDays(7) }, label = { Text(t("+۷ روز", "+7d")) })
                FilterChip(selected = false, onClick = { applyOffsetDays(30) }, label = { Text(t("+۳۰ روز", "+30d")) })
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                DateStepper(
                    label = t("سال", "Year"),
                    value = if (isPersian) Formatters.toPersianDigits(year.toString()) else year.toString(),
                    onDec = { syncPreview(year - 1, month, day) },
                    onInc = { syncPreview(year + 1, month, day) },
                    modifier = Modifier.weight(1f),
                )
                DateStepper(
                    label = t("ماه", "Month"),
                    value = if (isPersian) JALALI_MONTHS.getOrElse(month - 1) { month.toString() } else month.toString(),
                    onDec = { syncPreview(year, if (month > 1) month - 1 else 12, day) },
                    onInc = { syncPreview(year, if (month < 12) month + 1 else 1, day) },
                    modifier = Modifier.weight(1.2f),
                )
                DateStepper(
                    label = t("روز", "Day"),
                    value = if (isPersian) Formatters.toPersianDigits(day.toString()) else day.toString(),
                    onDec = { syncPreview(year, month, if (day > 1) day - 1 else 29) },
                    onInc = { syncPreview(year, month, if (day < 31) day + 1 else 1) },
                    modifier = Modifier.weight(0.9f),
                )
            }

            preview?.let { p ->
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = MaterialTheme.colorScheme.primaryContainer,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = "${Formatters.toPersianDigits(p.formatted)}  •  ${p.isoDate}",
                        modifier = Modifier.padding(12.dp),
                        textAlign = TextAlign.Center,
                        color = MaterialTheme.colorScheme.onPrimaryContainer,
                        style = MaterialTheme.typography.titleSmall,
                    )
                }
            }

            Button(
                onClick = { preview?.let(onPicked) ?: onDismiss() },
                modifier = Modifier
                    .fillMaxWidth()
                    .height(50.dp),
            ) {
                Text(t("تایید تاریخ", "Confirm Date"))
            }
        }
    }
}

@Composable
private fun DateStepper(
    label: String,
    value: String,
    onDec: () -> Unit,
    onInc: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val sem = LocalHesabixColors.current
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .background(sem.cardElevated)
            .padding(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onDec, modifier = Modifier.size(32.dp)) {
                Icon(Icons.Rounded.Remove, contentDescription = null, modifier = Modifier.size(16.dp))
            }
            Text(
                text = value,
                style = MaterialTheme.typography.labelLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            IconButton(onClick = onInc, modifier = Modifier.size(32.dp)) {
                Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
            }
        }
    }
}

@Composable
fun PinLockScreen(
    isPersian: Boolean,
    errorText: String?,
    canBiometric: Boolean,
    onSubmitPin: (String) -> Unit,
    onBiometricClick: () -> Unit,
) {
    val haptic = LocalHapticFeedback.current
    val sem = LocalHesabixColors.current
    var entered by remember { mutableStateOf("") }
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    LaunchedEffect(errorText) {
        if (!errorText.isNullOrEmpty()) {
            entered = ""
        }
    }

    Surface(modifier = Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 28.dp, vertical = 40.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Spacer(Modifier.height(16.dp))
                Box(
                    modifier = Modifier
                        .size(64.dp)
                        .clip(RoundedCornerShape(20.dp))
                        .background(MaterialTheme.colorScheme.primaryContainer),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Lock,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(32.dp),
                    )
                }
                Text(
                    text = t("حسابیکس قفل است", "Hesabix Locked"),
                    style = MaterialTheme.typography.headlineSmall,
                )
                Text(
                    text = t("رمز عددی یا اثر انگشت خود را وارد کنید", "Enter your PIN or use biometrics"),
                    style = MaterialTheme.typography.bodySmall,
                    color = sem.textMuted,
                )
                Spacer(Modifier.height(8.dp))
                CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                    Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        repeat(6) { idx ->
                            val filled = idx < entered.length
                            Box(
                                modifier = Modifier
                                    .size(16.dp)
                                    .clip(CircleShape)
                                    .background(if (filled) MaterialTheme.colorScheme.primary else Color.Transparent)
                                    .border(2.dp, if (filled) MaterialTheme.colorScheme.primary else sem.cardBorder, CircleShape),
                            )
                        }
                    }
                }
                if (!errorText.isNullOrBlank()) {
                    Text(
                        text = errorText,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }

            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    listOf(
                        listOf("1", "2", "3"),
                        listOf("4", "5", "6"),
                        listOf("7", "8", "9"),
                    ).forEach { row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                            row.forEach { d ->
                                PinKey(
                                    label = if (isPersian) Formatters.toPersianDigits(d) else d,
                                    onClick = {
                                        haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                        if (entered.length < 6) {
                                            entered += d
                                            if (entered.length == 4 || entered.length == 6) {
                                                // Auto-unlock works for 4-digit PINs immediately on user confirm.
                                            }
                                        }
                                    },
                                )
                            }
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                        Surface(
                            onClick = {
                                if (canBiometric) onBiometricClick()
                            },
                            shape = CircleShape,
                            color = if (canBiometric) MaterialTheme.colorScheme.primaryContainer else Color.Transparent,
                            modifier = Modifier.size(68.dp),
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                if (canBiometric) {
                                    Icon(
                                        Icons.Rounded.Fingerprint,
                                        contentDescription = t("اثر انگشت", "Biometric unlock"),
                                        tint = MaterialTheme.colorScheme.primary,
                                        modifier = Modifier.size(30.dp),
                                    )
                                }
                            }
                        }
                        PinKey(
                            label = if (isPersian) Formatters.toPersianDigits("0") else "0",
                            onClick = {
                                haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                if (entered.length < 6) entered += "0"
                            },
                        )
                        Surface(
                            onClick = {
                                if (entered.isNotEmpty()) entered = entered.dropLast(1)
                            },
                            shape = CircleShape,
                            color = sem.cardElevated,
                            modifier = Modifier.size(68.dp),
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                Icon(
                                    Icons.Rounded.Backspace,
                                    contentDescription = t("پاک کردن", "Backspace"),
                                    modifier = Modifier.size(22.dp),
                                )
                            }
                        }
                    }
                }
            }

            Button(
                onClick = { if (entered.length >= 4) onSubmitPin(entered) },
                enabled = entered.length >= 4,
                modifier = Modifier
                    .fillMaxWidth()
                    .height(52.dp),
                shape = RoundedCornerShape(16.dp),
            ) {
                Text(t("باز کردن قفل", "Unlock"), fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun PinKey(label: String, onClick: () -> Unit) {
    val sem = LocalHesabixColors.current
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = sem.cardElevated,
        modifier = Modifier.size(68.dp),
    ) {
        Box(contentAlignment = Alignment.Center) {
            Text(text = label, style = MaterialTheme.typography.headlineSmall)
        }
    }
}

@Composable
fun BrandLogoBadge(
    logoBase64: String?,
    brandName: String,
    size: Dp = 40.dp,
    cornerRadius: Dp = 12.dp,
    modifier: Modifier = Modifier,
) {
    val sem = LocalHesabixColors.current
    val bitmap = remember(logoBase64) {
        if (logoBase64.isNullOrBlank()) {
            null
        } else {
            runCatching {
                val bytes = Base64.decode(logoBase64, Base64.DEFAULT)
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }.getOrNull()
        }
    }
    Box(
        modifier = modifier
            .size(size)
            .clip(RoundedCornerShape(cornerRadius))
            .background(Brush.linearGradient(listOf(sem.heroStart, sem.heroEnd))),
        contentAlignment = Alignment.Center,
    ) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = brandName,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Icon(
                imageVector = Icons.Rounded.AccountBalanceWallet,
                contentDescription = brandName,
                tint = Color(0xFF99F6E4),
                modifier = Modifier.size(size * 0.55f),
            )
        }
    }
}
