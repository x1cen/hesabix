package ir.hesabix.app.ui.screens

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
import androidx.compose.material.icons.rounded.AccountBalance
import androidx.compose.material.icons.rounded.AccountBalanceWallet
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.CalendarMonth
import androidx.compose.material.icons.rounded.Payments
import androidx.compose.material.icons.rounded.ReceiptLong
import androidx.compose.material.icons.rounded.Sms
import androidx.compose.material.icons.rounded.SwapHoriz
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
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
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.CheckItem
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.ParsedBankSms
import ir.hesabix.app.ui.components.EmptyStateView
import ir.hesabix.app.ui.components.JalaliDatePickerSheet
import ir.hesabix.app.ui.components.MetricTile
import ir.hesabix.app.ui.components.SectionHeader
import ir.hesabix.app.ui.components.StatusPill
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.math.BigDecimal
import java.math.RoundingMode

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TreasuryScreen(
    isPersian: Boolean,
    isToman: Boolean,
    dashboard: FullDashboard,
    initialMode: String = "vaults",
    onModeConsumed: () -> Unit,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")

    var activeTab by remember { mutableIntStateOf(0) }
    var entryKind by remember { mutableStateOf("receipt") }
    var entryAmount by remember { mutableStateOf("") }
    var entryCategory by remember { mutableStateOf("") }
    var entryRefNo by remember { mutableStateOf("") }
    var entryDesc by remember { mutableStateOf("") }
    var entryDateIso by remember { mutableStateOf(dashboard.isoToday) }
    var entryDateJalali by remember { mutableStateOf(dashboard.jalaliToday) }
    var entryPersonId by remember { mutableStateOf<String?>(null) }
    var smsText by remember { mutableStateOf("") }
    var smsResult by remember { mutableStateOf<ParsedBankSms?>(null) }
    var showSmsBox by remember { mutableStateOf(false) }

    val defaultBankKey = dashboard.banks.firstOrNull()?.let { "bank:${it.id}" }
    val defaultCashKey = dashboard.cashRegisters.firstOrNull()?.let { "cash:${it.id}" }
    var sourceVaultKey by remember { mutableStateOf(defaultBankKey ?: defaultCashKey ?: "cash:") }
    var targetVaultKey by remember { mutableStateOf(defaultCashKey ?: defaultBankKey ?: "cash:") }

    var showAddBankSheet by remember { mutableStateOf(false) }
    var showAddCashSheet by remember { mutableStateOf(false) }
    var showAddPettySheet by remember { mutableStateOf(false) }
    var showAddCheckSheet by remember { mutableStateOf(false) }
    var showEntryDateSheet by remember { mutableStateOf(false) }
    var statusTargetCheck by remember { mutableStateOf<CheckItem?>(null) }

    LaunchedEffect(initialMode) {
        when (initialMode) {
            "entry" -> {
                activeTab = 1
                entryKind = "receipt"
                showSmsBox = false
                onModeConsumed()
            }
            "expense" -> {
                activeTab = 1
                entryKind = "expense"
                showSmsBox = false
                onModeConsumed()
            }
            "sms" -> {
                activeTab = 1
                showSmsBox = true
                onModeConsumed()
            }
            "checks" -> {
                activeTab = 2
                onModeConsumed()
            }
        }
    }

    val vaultChoices = remember(dashboard.banks, dashboard.cashRegisters, dashboard.pettyCash) {
        buildList {
            dashboard.banks.forEach { add(Pair("bank:${it.id}", "${t("بانک", "Bank")}: ${it.name}")) }
            dashboard.cashRegisters.forEach { add(Pair("cash:${it.id}", "${t("صندوق", "Cash")}: ${it.name}")) }
            dashboard.pettyCash.forEach { add(Pair("petty:${it.id}", "${t("تنخواه", "Petty")}: ${it.name}")) }
        }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        PrimaryTabRow(selectedTabIndex = activeTab) {
            Tab(
                selected = activeTab == 0,
                onClick = { activeTab = 0 },
                text = { Text(t("بانک و صندوق", "Vaults")) },
                icon = { Icon(Icons.Rounded.AccountBalance, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
            Tab(
                selected = activeTab == 1,
                onClick = { activeTab = 1 },
                text = { Text(t("تراکنش و پیامک", "Entries & SMS")) },
                icon = { Icon(Icons.Rounded.SwapHoriz, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
            Tab(
                selected = activeTab == 2,
                onClick = { activeTab = 2 },
                text = { Text(t("چک صیادی", "Checks")) },
                icon = { Icon(Icons.Rounded.ReceiptLong, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
        }

        when (activeTab) {
            0 -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                item(key = "vault_summary") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        MetricTile(
                            label = t("بانک‌ها", "Banks"),
                            value = Formatters.formatMoney(dashboard.kpis.bankTotal, isToman, isPersian),
                            accent = sem.info,
                            icon = Icons.Rounded.AccountBalance,
                            modifier = Modifier.weight(1f),
                        )
                        MetricTile(
                            label = t("صندوق و تنخواه", "Cash & Petty"),
                            value = Formatters.formatMoney(
                                (Formatters.parseBigDecimalOrZero(dashboard.kpis.cashTotal) +
                                    Formatters.parseBigDecimalOrZero(dashboard.kpis.pettyTotal)).toPlainString(),
                                isToman,
                                isPersian,
                            ),
                            accent = sem.positive,
                            icon = Icons.Rounded.Payments,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }

                item(key = "vault_actions") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        OutlinedButton(onClick = { showAddBankSheet = true }, modifier = Modifier.weight(1f)) {
                            Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(t("بانک", "Bank"), maxLines = 1)
                        }
                        OutlinedButton(onClick = { showAddCashSheet = true }, modifier = Modifier.weight(1f)) {
                            Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(t("صندوق", "Cash"), maxLines = 1)
                        }
                        OutlinedButton(onClick = { showAddPettySheet = true }, modifier = Modifier.weight(1f)) {
                            Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(t("تنخواه", "Petty"), maxLines = 1)
                        }
                    }
                }

                item(key = "banks_header") { SectionHeader(t("حساب‌های بانکی", "Bank Accounts")) }
                if (dashboard.banks.isEmpty()) {
                    item(key = "banks_empty") {
                        EmptyStateView(
                            icon = Icons.Rounded.AccountBalance,
                            title = t("حساب بانکی ثبت نشده", "No bank accounts yet"),
                            subtitle = t("شماره کارت و شبا را برای مدیریت واریز و برداشت اضافه کنید.", "Add a bank account to track balances."),
                            actionLabel = t("افزودن حساب بانکی", "Add Bank"),
                            onAction = { showAddBankSheet = true },
                        )
                    }
                } else {
                    items(dashboard.banks, key = { it.id }) { bank ->
                        VaultCard(
                            title = bank.name,
                            subtitle = listOfNotNull(bank.bankName, bank.cardNumber ?: bank.shebaNumber).joinToString(" • ").ifBlank { bank.code },
                            balance = Formatters.formatMoney(bank.balance, isToman, isPersian),
                            tint = sem.info,
                            container = sem.infoContainer,
                            icon = Icons.Rounded.AccountBalance,
                        )
                    }
                }

                item(key = "cash_header") { SectionHeader(t("صندوق‌ها", "Cash Registers")) }
                items(dashboard.cashRegisters, key = { it.id }) { cash ->
                    VaultCard(
                        title = cash.name,
                        subtitle = cash.code,
                        balance = Formatters.formatMoney(cash.balance, isToman, isPersian),
                        tint = sem.positive,
                        container = sem.positiveContainer,
                        icon = Icons.Rounded.Payments,
                    )
                }

                item(key = "petty_header") { SectionHeader(t("تنخواه‌داران", "Petty Cash")) }
                if (dashboard.pettyCash.isEmpty()) {
                    item(key = "petty_empty") {
                        Text(
                            t("هنوز تنخواه‌داری ثبت نشده است.", "No petty cash accounts yet."),
                            style = MaterialTheme.typography.bodySmall,
                            color = sem.textMuted,
                        )
                    }
                } else {
                    items(dashboard.pettyCash, key = { it.id }) { petty ->
                        VaultCard(
                            title = petty.name,
                            subtitle = petty.holderName ?: petty.code,
                            balance = Formatters.formatMoney(petty.balance, isToman, isPersian),
                            tint = sem.warning,
                            container = sem.warningContainer,
                            icon = Icons.Rounded.AccountBalanceWallet,
                        )
                    }
                }
            }

            1 -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                item(key = "sms_assistant") {
                    Surface(
                        shape = RoundedCornerShape(18.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, if (showSmsBox) MaterialTheme.colorScheme.primary else sem.cardBorder),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(
                            modifier = Modifier.padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Icon(Icons.Rounded.Sms, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                                    Column {
                                        Text(t("دستیار هوشمند پیامک بانکی (آفلاین)", "Offline Bank SMS Parser"), style = MaterialTheme.typography.titleSmall)
                                        Text(
                                            t("متن پیامک واریز یا برداشت را بچسبانید تا خودکار استخراج شود", "Paste any Iranian bank SMS to pre-fill amount & bank"),
                                            style = MaterialTheme.typography.labelSmall,
                                            color = sem.textMuted,
                                        )
                                    }
                                }
                                FilterChip(
                                    selected = showSmsBox,
                                    onClick = { showSmsBox = !showSmsBox },
                                    label = { Text(if (showSmsBox) t("بستن", "Hide") else t("باز کردن", "Open")) },
                                )
                            }

                            if (showSmsBox) {
                                OutlinedTextField(
                                    value = smsText,
                                    onValueChange = { smsText = it },
                                    label = { Text(t("متن پیامک بانکی", "Bank SMS text")) },
                                    minLines = 3,
                                    maxLines = 5,
                                    shape = RoundedCornerShape(12.dp),
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                Button(
                                    onClick = {
                                        if (smsText.isBlank()) return@Button
                                        scope.launch {
                                            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.parseBankSms(smsText) }
                                            when (res) {
                                                is BridgeResult.Ok -> {
                                                    smsResult = res.data
                                                    entryKind = res.data.suggestedKind
                                                    val amt = Formatters.parseBigDecimalOrZero(res.data.amountRial)
                                                    entryAmount = if (isToman) {
                                                        amt.divide(BigDecimal(10), 0, RoundingMode.HALF_UP).toPlainString()
                                                    } else {
                                                        amt.stripTrailingZeros().toPlainString()
                                                    }
                                                    entryDesc = res.data.summary
                                                    onMessage(t("اطلاعات پیامک استخراج و در فرم قرار گرفت.", "SMS parsed and applied to form."))
                                                }
                                                is BridgeResult.Err -> onMessage(res.message)
                                            }
                                        }
                                    },
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    Text(t("تحلیل و پر کردن خودکار فرم", "Parse & Pre-fill Form"))
                                }
                                smsResult?.let { parsed ->
                                    Surface(
                                        shape = RoundedCornerShape(12.dp),
                                        color = sem.positiveContainer,
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        Text(
                                            text = "${parsed.bankName ?: t("بانک", "Bank")} • ${Formatters.formatMoney(parsed.amountRial, isToman, isPersian)} • ${Formatters.invoiceKindLabel(parsed.suggestedKind, isPersian)}",
                                            modifier = Modifier.padding(10.dp),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = sem.positive,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }

                item(key = "entry_form") {
                    Surface(
                        shape = RoundedCornerShape(18.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, sem.cardBorder),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(
                            modifier = Modifier.padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Text(t("ثبت عملیات خزانه‌داری", "New Treasury Entry"), style = MaterialTheme.typography.titleSmall)

                            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                listOf("receipt", "payment", "expense", "income", "transfer").forEach { k ->
                                    item(key = k) {
                                        FilterChip(
                                            selected = entryKind == k,
                                            onClick = { entryKind = k },
                                            label = { Text(Formatters.invoiceKindLabel(k, isPersian)) },
                                        )
                                    }
                                }
                            }

                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedTextField(
                                    value = entryAmount,
                                    onValueChange = { entryAmount = it },
                                    label = { Text(t("مبلغ ($unitLabel)", "Amount ($unitLabel)")) },
                                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                    singleLine = true,
                                    shape = RoundedCornerShape(12.dp),
                                    modifier = Modifier.weight(1.2f),
                                )
                                OutlinedButton(
                                    onClick = { showEntryDateSheet = true },
                                    shape = RoundedCornerShape(12.dp),
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(56.dp),
                                ) {
                                    Icon(Icons.Rounded.CalendarMonth, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text(
                                        if (isPersian) Formatters.toPersianDigits(entryDateJalali) else entryDateIso,
                                        maxLines = 1,
                                    )
                                }
                            }

                            if (vaultChoices.isNotEmpty()) {
                                if (entryKind == "transfer" || entryKind == "payment" || entryKind == "expense") {
                                    Text(t("مبدا وجه", "Source Vault"), style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                                    LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        items(vaultChoices, key = { "src-${it.first}" }) { (key, label) ->
                                            FilterChip(selected = sourceVaultKey == key, onClick = { sourceVaultKey = key }, label = { Text(label) })
                                        }
                                    }
                                }
                                if (entryKind == "transfer" || entryKind == "receipt" || entryKind == "income") {
                                    Text(t("مقصد وجه", "Target Vault"), style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                                    LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        items(vaultChoices, key = { "tgt-${it.first}" }) { (key, label) ->
                                            FilterChip(selected = targetVaultKey == key, onClick = { targetVaultKey = key }, label = { Text(label) })
                                        }
                                    }
                                }
                            }

                            if ((entryKind == "receipt" || entryKind == "payment") && dashboard.persons.isNotEmpty()) {
                                Text(t("طرف حساب (اختیاری)", "Person (optional)"), style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    item {
                                        FilterChip(selected = entryPersonId == null, onClick = { entryPersonId = null }, label = { Text(t("هیچکدام", "None")) })
                                    }
                                    items(dashboard.persons.take(12), key = { it.id }) { p ->
                                        FilterChip(selected = entryPersonId == p.id, onClick = { entryPersonId = p.id }, label = { Text(p.aliasName) })
                                    }
                                }
                            }

                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedTextField(
                                    value = entryCategory,
                                    onValueChange = { entryCategory = it },
                                    label = { Text(t("سرفصل / دسته‌بندی", "Category")) },
                                    singleLine = true,
                                    shape = RoundedCornerShape(12.dp),
                                    modifier = Modifier.weight(1f),
                                )
                                OutlinedTextField(
                                    value = entryRefNo,
                                    onValueChange = { entryRefNo = it },
                                    label = { Text(t("شماره پیگیری", "Ref #")) },
                                    singleLine = true,
                                    shape = RoundedCornerShape(12.dp),
                                    modifier = Modifier.weight(1f),
                                )
                            }

                            OutlinedTextField(
                                value = entryDesc,
                                onValueChange = { entryDesc = it },
                                label = { Text(t("شرح عملیات", "Description")) },
                                singleLine = true,
                                shape = RoundedCornerShape(12.dp),
                                modifier = Modifier.fillMaxWidth(),
                            )

                            Button(
                                onClick = {
                                    val rialStr = Formatters.toRialAmount(entryAmount, isToman)
                                    if (Formatters.parseBigDecimalOrZero(rialStr) <= BigDecimal.ZERO) {
                                        onMessage(t("مبلغ معتبر وارد کنید.", "Enter a valid positive amount."))
                                        return@Button
                                    }
                                    val src = sourceVaultKey.split(":", limit = 2)
                                    val tgt = targetVaultKey.split(":", limit = 2)
                                    scope.launch {
                                        val res = withContext(Dispatchers.IO) {
                                            HesabixNativeBridge.createTreasuryEntry(
                                                entryKind = entryKind,
                                                amount = rialStr,
                                                entryDate = entryDateIso,
                                                personId = entryPersonId,
                                                sourceKind = src.getOrNull(0),
                                                sourceId = src.getOrNull(1),
                                                targetKind = tgt.getOrNull(0),
                                                targetId = tgt.getOrNull(1),
                                                category = entryCategory.trim(),
                                                referenceNo = entryRefNo.trim(),
                                                description = entryDesc.trim(),
                                            )
                                        }
                                        when (res) {
                                            is BridgeResult.Ok -> {
                                                entryAmount = ""
                                                entryCategory = ""
                                                entryRefNo = ""
                                                entryDesc = ""
                                                smsResult = null
                                                onMessage(t("ثبت شد (${res.data})", "Saved (${res.data})"))
                                                onRefresh()
                                            }
                                            is BridgeResult.Err -> onMessage(res.message)
                                        }
                                    }
                                },
                                shape = RoundedCornerShape(14.dp),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(48.dp),
                            ) {
                                Text(t("ثبت تراکنش خزانه‌داری", "Post Treasury Entry"))
                            }
                        }
                    }
                }

                item(key = "entries_header") { SectionHeader(t("آخرین تراکنش‌های خزانه", "Recent Treasury Entries")) }
                if (dashboard.treasuryEntries.isEmpty()) {
                    item(key = "entries_empty") {
                        EmptyStateView(
                            icon = Icons.Rounded.SwapHoriz,
                            title = t("تراکنشی ثبت نشده", "No treasury entries yet"),
                            subtitle = t("دریافت، پرداخت، هزینه یا انتقال وجه را از بالا ثبت کنید.", "Record receipts, payments, expenses, or transfers above."),
                        )
                    }
                } else {
                    items(dashboard.treasuryEntries, key = { it.id }) { e ->
                        val isIn = e.entryKind == "receipt" || e.entryKind == "income"
                        val tint = when (e.entryKind) {
                            "receipt", "income" -> sem.positive
                            "transfer" -> sem.info
                            else -> sem.negative
                        }
                        Surface(
                            shape = RoundedCornerShape(14.dp),
                            color = MaterialTheme.colorScheme.surface,
                            border = BorderStroke(1.dp, sem.cardBorder),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(12.dp),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(
                                        e.description?.takeIf { it.isNotBlank() } ?: Formatters.invoiceKindLabel(e.entryKind, isPersian),
                                        style = MaterialTheme.typography.titleSmall,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        listOfNotNull(
                                            Formatters.invoiceKindLabel(e.entryKind, isPersian),
                                            e.personName,
                                            if (isPersian) Formatters.toPersianDigits(e.jalaliDate) else e.entryDate,
                                        ).joinToString(" • "),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = sem.textMuted,
                                    )
                                }
                                Text(
                                    text = (if (isIn) "+" else if (e.entryKind == "transfer") "" else "-") +
                                        Formatters.formatMoney(e.amount, isToman, isPersian),
                                    style = MaterialTheme.typography.titleSmall,
                                    color = tint,
                                )
                            }
                        }
                    }
                }
            }

            else -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                item(key = "check_add_bar") {
                    Button(
                        onClick = { showAddCheckSheet = true },
                        shape = RoundedCornerShape(14.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(48.dp),
                    ) {
                        Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(t("ثبت چک صیادی جدید", "Register New Sayad Check"))
                    }
                }

                if (dashboard.checks.isEmpty()) {
                    item(key = "checks_empty") {
                        EmptyStateView(
                            icon = Icons.Rounded.ReceiptLong,
                            title = t("چکی ثبت نشده است", "No checks registered"),
                            subtitle = t("چک‌های دریافتی و پرداختی با هشدار سررسید و شناسه ۱۶ رقمی صیادی.", "Track received and issued Sayad checks with due alerts."),
                            actionLabel = t("ثبت اولین چک", "Add First Check"),
                            onAction = { showAddCheckSheet = true },
                        )
                    }
                } else {
                    items(dashboard.checks, key = { it.id }) { chk ->
                        val statusTint = when (chk.status) {
                            "cleared" -> sem.positive
                            "bounced", "cancelled" -> sem.negative
                            "deposited", "endorsed" -> sem.info
                            else -> if (chk.daysUntilDue < 0) sem.negative else sem.warning
                        }
                        val statusBg = when (chk.status) {
                            "cleared" -> sem.positiveContainer
                            "bounced", "cancelled" -> sem.negativeContainer
                            "deposited", "endorsed" -> sem.infoContainer
                            else -> if (chk.daysUntilDue < 0) sem.negativeContainer else sem.warningContainer
                        }
                        Surface(
                            onClick = { statusTargetCheck = chk },
                            shape = RoundedCornerShape(16.dp),
                            color = MaterialTheme.colorScheme.surface,
                            border = BorderStroke(1.dp, sem.cardBorder),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(
                                modifier = Modifier.padding(14.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                                        StatusPill(
                                            label = if (chk.direction == "receivable") t("دریافتی", "Received") else t("پرداختی", "Issued"),
                                            containerColor = if (chk.direction == "receivable") sem.positiveContainer else sem.negativeContainer,
                                            contentColor = if (chk.direction == "receivable") sem.positive else sem.negative,
                                        )
                                        StatusPill(
                                            label = Formatters.checkStatusLabel(chk.status, isPersian),
                                            containerColor = statusBg,
                                            contentColor = statusTint,
                                        )
                                    }
                                    Text(
                                        Formatters.formatMoney(chk.amount, isToman, isPersian),
                                        style = MaterialTheme.typography.titleSmall,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                                Text(
                                    text = "${t("شماره چک", "Check #")}: ${chk.checkNumber}" +
                                        (chk.bankName?.let { " • $it" } ?: ""),
                                    style = MaterialTheme.typography.bodyMedium,
                                )
                                chk.sayadCode?.let { sc ->
                                    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                                        Text(
                                            "${t("صیاد", "Sayad")}: $sc",
                                            style = MaterialTheme.typography.labelSmall,
                                            color = sem.textMuted,
                                        )
                                    }
                                }
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text(
                                        "${t("سررسید", "Due")}: ${if (isPersian) Formatters.toPersianDigits(chk.jalaliDueDate) else chk.dueDate}",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = sem.textMuted,
                                    )
                                    if (chk.status != "cleared" && chk.status != "cancelled") {
                                        val dueLabel = when {
                                            chk.daysUntilDue < 0 -> t("${Formatters.toPersianDigits((-chk.daysUntilDue).toString())} روز گذشته", "${-chk.daysUntilDue}d overdue")
                                            chk.daysUntilDue == 0L -> t("سررسید امروز!", "Due today!")
                                            else -> t("${Formatters.toPersianDigits(chk.daysUntilDue.toString())} روز مانده", "${chk.daysUntilDue}d left")
                                        }
                                        Text(dueLabel, style = MaterialTheme.typography.labelSmall, color = statusTint, fontWeight = FontWeight.SemiBold)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if (showEntryDateSheet) {
        JalaliDatePickerSheet(
            isPersian = isPersian,
            initialIsoDate = entryDateIso,
            onDismiss = { showEntryDateSheet = false },
            onPicked = { picked ->
                entryDateIso = picked.isoDate
                entryDateJalali = picked.formatted
                showEntryDateSheet = false
            },
        )
    }

    if (showAddBankSheet) {
        AddBankAccountSheet(isPersian, isToman, { showAddBankSheet = false }) { name, bName, card, sheba, openingRial ->
            scope.launch {
                val res = withContext(Dispatchers.IO) { HesabixNativeBridge.createBankAccount(name, bName, card, sheba, openingRial) }
                when (res) {
                    is BridgeResult.Ok -> {
                        showAddBankSheet = false
                        onMessage(t("حساب بانکی ثبت شد.", "Bank account added."))
                        onRefresh()
                    }
                    is BridgeResult.Err -> onMessage(res.message)
                }
            }
        }
    }

    if (showAddCashSheet) {
        SimpleVaultSheet(
            title = t("افزودن صندوق", "Add Cash Register"),
            isPersian = isPersian,
            isToman = isToman,
            showHolder = false,
            onDismiss = { showAddCashSheet = false },
        ) { name, _, openingRial ->
            scope.launch {
                val res = withContext(Dispatchers.IO) { HesabixNativeBridge.createCashRegister(name, openingRial) }
                when (res) {
                    is BridgeResult.Ok -> {
                        showAddCashSheet = false
                        onMessage(t("صندوق ثبت شد.", "Cash register added."))
                        onRefresh()
                    }
                    is BridgeResult.Err -> onMessage(res.message)
                }
            }
        }
    }

    if (showAddPettySheet) {
        SimpleVaultSheet(
            title = t("افزودن تنخواه‌دار", "Add Petty Cash"),
            isPersian = isPersian,
            isToman = isToman,
            showHolder = true,
            onDismiss = { showAddPettySheet = false },
        ) { name, holder, openingRial ->
            scope.launch {
                val res = withContext(Dispatchers.IO) { HesabixNativeBridge.createPettyCash(name, holder, openingRial) }
                when (res) {
                    is BridgeResult.Ok -> {
                        showAddPettySheet = false
                        onMessage(t("تنخواه‌دار ثبت شد.", "Petty cash added."))
                        onRefresh()
                    }
                    is BridgeResult.Err -> onMessage(res.message)
                }
            }
        }
    }

    if (showAddCheckSheet) {
        AddCheckSheet(
            isPersian = isPersian,
            isToman = isToman,
            dashboard = dashboard,
            onDismiss = { showAddCheckSheet = false },
            onSubmit = { direction, number, sayad, bankName, personId, bankId, dueIso, amtRial, notes ->
                scope.launch {
                    val res = withContext(Dispatchers.IO) {
                        HesabixNativeBridge.createCheck(direction, number, sayad, bankName, personId, bankId, dueIso, amtRial, notes)
                    }
                    when (res) {
                        is BridgeResult.Ok -> {
                            showAddCheckSheet = false
                            onMessage(t("چک صیادی ثبت شد.", "Check registered."))
                            onRefresh()
                        }
                        is BridgeResult.Err -> onMessage(res.message)
                    }
                }
            },
        )
    }

    statusTargetCheck?.let { chk ->
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(onDismissRequest = { statusTargetCheck = null }, sheetState = sheetState) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(t("تغییر وضعیت چک ${chk.checkNumber}", "Update Check ${chk.checkNumber}"), style = MaterialTheme.typography.titleMedium)
                listOf("in_hand", "deposited", "cleared", "bounced", "endorsed", "cancelled").forEach { st ->
                    OutlinedButton(
                        onClick = {
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    HesabixNativeBridge.updateCheckStatus(chk.id, st, chk.bankAccountId)
                                }
                                when (res) {
                                    is BridgeResult.Ok -> {
                                        statusTargetCheck = null
                                        onMessage(t("وضعیت به «${Formatters.checkStatusLabel(st, true)}» تغییر کرد.", "Status updated to ${Formatters.checkStatusLabel(st, false)}."))
                                        onRefresh()
                                    }
                                    is BridgeResult.Err -> onMessage(res.message)
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(Formatters.checkStatusLabel(st, isPersian))
                    }
                }
            }
        }
    }
}

@Composable
private fun VaultCard(
    title: String,
    subtitle: String,
    balance: String,
    tint: androidx.compose.ui.graphics.Color,
    container: androidx.compose.ui.graphics.Color,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
) {
    val sem = LocalHesabixColors.current
    Surface(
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
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                modifier = Modifier.weight(1f),
            ) {
                Box(
                    modifier = Modifier
                        .size(42.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(container),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(22.dp))
                }
                Column {
                    Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(subtitle, style = MaterialTheme.typography.labelSmall, color = sem.textMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            Text(balance, style = MaterialTheme.typography.titleSmall, color = tint, fontWeight = FontWeight.Bold)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddBankAccountSheet(
    isPersian: Boolean,
    isToman: Boolean,
    onDismiss: () -> Unit,
    onSave: (name: String, bankName: String, card: String, sheba: String, openingRial: String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by remember { mutableStateOf("") }
    var bankName by remember { mutableStateOf("") }
    var card by remember { mutableStateOf("") }
    var sheba by remember { mutableStateOf("") }
    var opening by remember { mutableStateOf("") }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("افزودن حساب بانکی", "Add Bank Account"), style = MaterialTheme.typography.titleMedium)
            OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(t("عنوان حساب", "Account Title")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = bankName, onValueChange = { bankName = it }, label = { Text(t("نام بانک (ملت، ملی، ...)", "Bank Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = card, onValueChange = { card = it }, label = { Text(t("شماره کارت", "Card Number")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = sheba, onValueChange = { sheba = it }, label = { Text(t("شماره شبا (IR...)", "IBAN / Sheba")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = opening, onValueChange = { opening = it }, label = { Text(t("موجودی اولیه ($unitLabel)", "Opening Balance ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(
                onClick = { if (name.isNotBlank()) onSave(name.trim(), bankName.trim(), card.trim(), sheba.trim(), Formatters.toRialAmount(opening, isToman)) },
                enabled = name.isNotBlank(),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(t("ذخیره حساب بانکی", "Save Bank Account"))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SimpleVaultSheet(
    title: String,
    isPersian: Boolean,
    isToman: Boolean,
    showHolder: Boolean,
    onDismiss: () -> Unit,
    onSave: (name: String, holder: String, openingRial: String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by remember { mutableStateOf("") }
    var holder by remember { mutableStateOf("") }
    var opening by remember { mutableStateOf("") }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(t("نام", "Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            if (showHolder) {
                OutlinedTextField(value = holder, onValueChange = { holder = it }, label = { Text(t("نام تنخواه‌دار", "Custodian Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            }
            OutlinedTextField(value = opening, onValueChange = { opening = it }, label = { Text(t("موجودی اولیه ($unitLabel)", "Opening Balance ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(
                onClick = { if (name.isNotBlank()) onSave(name.trim(), holder.trim(), Formatters.toRialAmount(opening, isToman)) },
                enabled = name.isNotBlank(),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(t("ذخیره", "Save"))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddCheckSheet(
    isPersian: Boolean,
    isToman: Boolean,
    dashboard: FullDashboard,
    onDismiss: () -> Unit,
    onSubmit: (direction: String, number: String, sayad: String, bankName: String, personId: String?, bankId: String?, dueIso: String, amtRial: String, notes: String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var direction by remember { mutableStateOf("receivable") }
    var number by remember { mutableStateOf("") }
    var sayad by remember { mutableStateOf("") }
    var bankName by remember { mutableStateOf("") }
    var amount by remember { mutableStateOf("") }
    var notes by remember { mutableStateOf("") }
    var dueIso by remember { mutableStateOf(Formatters.isoDateWithOffset(30)) }
    var dueJalali by remember { mutableStateOf(dueIso) }
    var showDatePicker by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.convertJalali(isoDate = dueIso) }
        if (res is BridgeResult.Ok) dueJalali = res.data.formatted
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("ثبت چک صیادی", "Register Sayad Check"), style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = direction == "receivable", onClick = { direction = "receivable" }, label = { Text(t("دریافتی", "Received")) })
                FilterChip(selected = direction == "payable", onClick = { direction = "payable" }, label = { Text(t("پرداختی", "Issued")) })
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = number, onValueChange = { number = it }, label = { Text(t("شماره چک", "Check #")) }, singleLine = true, modifier = Modifier.weight(1f))
                OutlinedTextField(value = amount, onValueChange = { amount = it }, label = { Text(t("مبلغ ($unitLabel)", "Amount ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(1.2f))
            }
            OutlinedTextField(value = sayad, onValueChange = { sayad = it.filter { ch -> ch.isDigit() }.take(16) }, label = { Text(t("شناسه ۱۶ رقمی صیادی", "16-digit Sayad ID")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = bankName, onValueChange = { bankName = it }, label = { Text(t("نام بانک صادرکننده", "Bank Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedButton(onClick = { showDatePicker = true }, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Rounded.CalendarMonth, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text("${t("تاریخ سررسید", "Due Date")}: ${if (isPersian) Formatters.toPersianDigits(dueJalali) else dueIso}")
            }
            OutlinedTextField(value = notes, onValueChange = { notes = it }, label = { Text(t("بابت / توضیحات", "Notes")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(
                onClick = {
                    val amtRial = Formatters.toRialAmount(amount, isToman)
                    if (number.isNotBlank() && Formatters.parseBigDecimalOrZero(amtRial) > BigDecimal.ZERO) {
                        onSubmit(
                            direction,
                            number.trim(),
                            sayad.trim(),
                            bankName.trim(),
                            null,
                            dashboard.banks.firstOrNull()?.id,
                            dueIso,
                            amtRial,
                            notes.trim(),
                        )
                    }
                },
                enabled = number.isNotBlank() && amount.isNotBlank(),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(t("ثبت چک", "Save Check"))
            }
        }
    }

    if (showDatePicker) {
        JalaliDatePickerSheet(
            isPersian = isPersian,
            initialIsoDate = dueIso,
            onDismiss = { showDatePicker = false },
            onPicked = { picked ->
                dueIso = picked.isoDate
                dueJalali = picked.formatted
                showDatePicker = false
            },
        )
    }
}
