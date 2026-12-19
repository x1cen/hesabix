package ir.hesabix.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.CalendarMonth
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.PersonSearch
import androidx.compose.material.icons.rounded.PointOfSale
import androidx.compose.material.icons.rounded.Remove
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material.icons.rounded.ShoppingCart
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.InvoiceCartLine
import ir.hesabix.app.bridge.InvoiceCreatedFull
import ir.hesabix.app.bridge.PersonItem
import ir.hesabix.app.bridge.ProductItem
import ir.hesabix.app.ui.components.EmptyStateView
import ir.hesabix.app.ui.components.JalaliDatePickerSheet
import ir.hesabix.app.ui.components.SectionHeader
import ir.hesabix.app.ui.components.StatusPill
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.math.BigDecimal
import java.math.RoundingMode

private val INVOICE_KINDS = listOf(
    "invoice_sales",
    "invoice_purchase",
    "invoice_sales_return",
    "invoice_purchase_return",
    "invoice_proforma",
    "invoice_wastage",
    "invoice_transfer",
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PosInvoiceScreen(
    isPersian: Boolean,
    isToman: Boolean,
    dashboard: FullDashboard,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")

    var activeTab by remember { mutableIntStateOf(0) }
    var kind by remember { mutableStateOf("invoice_sales") }
    var selectedPerson by remember { mutableStateOf<PersonItem?>(null) }
    var documentDateIso by remember { mutableStateOf(dashboard.isoToday) }
    var documentDateJalali by remember { mutableStateOf(dashboard.jalaliToday) }
    var description by remember { mutableStateOf("") }
    var invoiceDiscountInput by remember { mutableStateOf("") }
    var applyVat by remember { mutableStateOf(true) }
    var vatPercentInput by remember { mutableStateOf(dashboard.defaultVat.ifBlank { "10" }) }
    var paymentMethod by remember { mutableStateOf("credit") }
    var selectedVaultKey by remember {
        mutableStateOf(
            when {
                dashboard.banks.isNotEmpty() -> "bank:${dashboard.banks.first().id}"
                dashboard.cashRegisters.isNotEmpty() -> "cash:${dashboard.cashRegisters.first().id}"
                else -> "cash:"
            },
        )
    }

    val cart = remember { mutableStateListOf<InvoiceCartLine>() }
    var customItemName by remember { mutableStateOf("") }
    var customItemPrice by remember { mutableStateOf("") }
    var customItemQty by remember { mutableStateOf("1") }
    var productQuery by remember { mutableStateOf("") }
    var filteredProducts by remember { mutableStateOf(dashboard.products) }

    var showCustomerSheet by remember { mutableStateOf(false) }
    var showDateSheet by remember { mutableStateOf(false) }
    var showCustomItemSheet by remember { mutableStateOf(false) }
    var receiptSheetData by remember { mutableStateOf<InvoiceCreatedFull?>(null) }
    var submitting by remember { mutableStateOf(false) }

    LaunchedEffect(productQuery, dashboard.products) {
        if (productQuery.isBlank()) {
            filteredProducts = dashboard.products
        } else {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.searchProductsFull(productQuery.trim()) }
            if (res is BridgeResult.Ok) filteredProducts = res.data
        }
    }

    val subtotalRial = remember(cart.toList()) {
        cart.fold(BigDecimal.ZERO) { acc, line ->
            val q = Formatters.parseBigDecimalOrZero(line.quantity)
            val p = Formatters.parseBigDecimalOrZero(line.unitPrice)
            val d = Formatters.parseBigDecimalOrZero(line.discount)
            acc + (q.multiply(p) - d).max(BigDecimal.ZERO)
        }
    }
    val invoiceDiscRial = remember(invoiceDiscountInput, isToman) {
        Formatters.parseBigDecimalOrZero(Formatters.toRialAmount(invoiceDiscountInput, isToman))
    }
    val taxableBase = (subtotalRial - invoiceDiscRial).max(BigDecimal.ZERO)
    val vatPct = if (applyVat) Formatters.parseBigDecimalOrZero(vatPercentInput) else BigDecimal.ZERO
    val taxRial = remember(taxableBase, vatPct) {
        taxableBase.multiply(vatPct).divide(BigDecimal(100), 0, RoundingMode.HALF_UP)
    }
    val grandTotalRial = taxableBase + taxRial

    fun addProductToCart(product: ProductItem) {
        val existingIdx = cart.indexOfFirst { it.productId == product.id }
        if (existingIdx >= 0) {
            val cur = cart[existingIdx]
            val nextQty = Formatters.parseBigDecimalOrZero(cur.quantity) + BigDecimal.ONE
            cart[existingIdx] = cur.copy(quantity = nextQty.stripTrailingZeros().toPlainString())
        } else {
            cart.add(
                InvoiceCartLine(
                    key = "${product.id}-${System.nanoTime()}",
                    productId = product.id,
                    productName = product.name,
                    quantity = "1",
                    unitPrice = product.salePrice,
                    discount = "0",
                ),
            )
        }
    }

    val vaultChoices = remember(dashboard.banks, dashboard.cashRegisters, dashboard.pettyCash) {
        buildList {
            dashboard.banks.forEach { add(Triple("bank:${it.id}", "bank", "${t("بانک", "Bank")}: ${it.name}")) }
            dashboard.cashRegisters.forEach { add(Triple("cash:${it.id}", "cash", "${t("صندوق", "Cash")}: ${it.name}")) }
            dashboard.pettyCash.forEach { add(Triple("petty:${it.id}", "petty", "${t("تنخواه", "Petty")}: ${it.name}")) }
        }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        PrimaryTabRow(selectedTabIndex = activeTab) {
            Tab(
                selected = activeTab == 0,
                onClick = { activeTab = 0 },
                text = { Text(t("صدور فاکتور جدید", "New Invoice")) },
                icon = { Icon(Icons.Rounded.PointOfSale, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
            Tab(
                selected = activeTab == 1,
                onClick = { activeTab = 1 },
                text = { Text(t("تاریخچه (${Formatters.toPersianDigits(dashboard.recentDocuments.size.toString())})", "History (${dashboard.recentDocuments.size})")) },
                icon = { Icon(Icons.Rounded.History, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
        }

        if (activeTab == 0) {
            Box(modifier = Modifier.weight(1f)) {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 120.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    item(key = "kinds") {
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(INVOICE_KINDS) { k ->
                                FilterChip(
                                    selected = kind == k,
                                    onClick = { kind = k },
                                    label = { Text(Formatters.invoiceKindLabel(k, isPersian)) },
                                )
                            }
                        }
                    }

                    item(key = "party_date") {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Surface(
                                onClick = { showCustomerSheet = true },
                                shape = RoundedCornerShape(14.dp),
                                color = MaterialTheme.colorScheme.surface,
                                border = BorderStroke(1.dp, sem.cardBorder),
                                modifier = Modifier.weight(1.3f),
                            ) {
                                Row(
                                    modifier = Modifier.padding(12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Icon(Icons.Rounded.PersonSearch, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(20.dp))
                                    Column {
                                        Text(t("طرف حساب", "Party"), style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                                        Text(
                                            selectedPerson?.aliasName ?: t("مشتری عمومی", "Walk-in"),
                                            style = MaterialTheme.typography.bodyMedium,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                }
                            }
                            Surface(
                                onClick = { showDateSheet = true },
                                shape = RoundedCornerShape(14.dp),
                                color = MaterialTheme.colorScheme.surface,
                                border = BorderStroke(1.dp, sem.cardBorder),
                                modifier = Modifier.weight(1f),
                            ) {
                                Row(
                                    modifier = Modifier.padding(12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Icon(Icons.Rounded.CalendarMonth, contentDescription = null, tint = sem.info, modifier = Modifier.size(20.dp))
                                    Column {
                                        Text(t("تاریخ سند", "Date"), style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                                        Text(
                                            if (isPersian) Formatters.toPersianDigits(documentDateJalali) else documentDateIso,
                                            style = MaterialTheme.typography.bodyMedium,
                                            maxLines = 1,
                                        )
                                    }
                                }
                            }
                        }
                    }

                    item(key = "product_search") {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            SectionHeader(
                                title = t("افزودن کالا / خدمت", "Add Items"),
                                actionLabel = t("+ ردیف آزاد", "+ Custom"),
                                onAction = { showCustomItemSheet = true },
                            )
                            OutlinedTextField(
                                value = productQuery,
                                onValueChange = { productQuery = it },
                                placeholder = { Text(t("جستجو با نام، کد یا بارکد…", "Search name, code, barcode…")) },
                                leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                                singleLine = true,
                                shape = RoundedCornerShape(14.dp),
                                modifier = Modifier.fillMaxWidth(),
                            )
                            if (filteredProducts.isNotEmpty()) {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    items(filteredProducts.take(16), key = { it.id }) { prod ->
                                        Surface(
                                            onClick = { addProductToCart(prod) },
                                            shape = RoundedCornerShape(14.dp),
                                            color = MaterialTheme.colorScheme.surface,
                                            border = BorderStroke(1.dp, sem.cardBorder),
                                        ) {
                                            Column(
                                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                                                verticalArrangement = Arrangement.spacedBy(2.dp),
                                            ) {
                                                Text(
                                                    text = prod.name,
                                                    style = MaterialTheme.typography.labelLarge,
                                                    maxLines = 1,
                                                    overflow = TextOverflow.Ellipsis,
                                                )
                                                Text(
                                                    text = Formatters.formatMoney(prod.salePrice, isToman, isPersian),
                                                    style = MaterialTheme.typography.labelSmall,
                                                    color = MaterialTheme.colorScheme.primary,
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    item(key = "cart_header") {
                        SectionHeader(
                            title = t(
                                "سبد فاکتور (${Formatters.toPersianDigits(cart.size.toString())} ردیف)",
                                "Cart (${cart.size} items)",
                            ),
                            actionLabel = if (cart.isNotEmpty()) t("پاک کردن", "Clear") else null,
                            onAction = if (cart.isNotEmpty()) {
                                { cart.clear() }
                            } else {
                                null
                            },
                        )
                    }

                    if (cart.isEmpty()) {
                        item(key = "cart_empty") {
                            EmptyStateView(
                                icon = Icons.Rounded.ShoppingCart,
                                title = t("سبد فاکتور خالی است", "Cart is empty"),
                                subtitle = t("از کالاهای بالا انتخاب کنید یا یک ردیف آزاد اضافه نمایید.", "Tap a product above or add a custom line item."),
                                actionLabel = t("افزودن ردیف آزاد", "Add Custom Line"),
                                onAction = { showCustomItemSheet = true },
                            )
                        }
                    } else {
                        items(cart, key = { it.key }) { line ->
                            val lineIdx = cart.indexOfFirst { it.key == line.key }
                            val lineTotal = (
                                Formatters.parseBigDecimalOrZero(line.quantity)
                                    .multiply(Formatters.parseBigDecimalOrZero(line.unitPrice)) -
                                    Formatters.parseBigDecimalOrZero(line.discount)
                                ).max(BigDecimal.ZERO)

                            Surface(
                                shape = RoundedCornerShape(16.dp),
                                color = MaterialTheme.colorScheme.surface,
                                border = BorderStroke(1.dp, sem.cardBorder),
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Column(
                                    modifier = Modifier.padding(12.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            text = line.productName,
                                            style = MaterialTheme.typography.titleSmall,
                                            modifier = Modifier.weight(1f),
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        IconButton(
                                            onClick = { if (lineIdx >= 0) cart.removeAt(lineIdx) },
                                            modifier = Modifier.size(30.dp),
                                        ) {
                                            Icon(Icons.Rounded.DeleteOutline, contentDescription = null, tint = sem.negative, modifier = Modifier.size(18.dp))
                                        }
                                    }

                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                                            modifier = Modifier
                                                .clip(RoundedCornerShape(10.dp))
                                                .background(sem.cardElevated)
                                                .padding(horizontal = 4.dp, vertical = 2.dp),
                                        ) {
                                            IconButton(
                                                onClick = {
                                                    if (lineIdx >= 0) {
                                                        val q = Formatters.parseBigDecimalOrZero(line.quantity) - BigDecimal.ONE
                                                        if (q <= BigDecimal.ZERO) {
                                                            cart.removeAt(lineIdx)
                                                        } else {
                                                            cart[lineIdx] = line.copy(quantity = q.stripTrailingZeros().toPlainString())
                                                        }
                                                    }
                                                },
                                                modifier = Modifier.size(28.dp),
                                            ) {
                                                Icon(Icons.Rounded.Remove, contentDescription = null, modifier = Modifier.size(16.dp))
                                            }
                                            Text(
                                                text = Formatters.formatCompactDecimal(line.quantity, isPersian),
                                                style = MaterialTheme.typography.labelLarge,
                                                modifier = Modifier.padding(horizontal = 8.dp),
                                            )
                                            IconButton(
                                                onClick = {
                                                    if (lineIdx >= 0) {
                                                        val q = Formatters.parseBigDecimalOrZero(line.quantity) + BigDecimal.ONE
                                                        cart[lineIdx] = line.copy(quantity = q.stripTrailingZeros().toPlainString())
                                                    }
                                                },
                                                modifier = Modifier.size(28.dp),
                                            ) {
                                                Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                                            }
                                        }

                                        Column(horizontalAlignment = Alignment.End) {
                                            Text(
                                                text = Formatters.formatMoney(lineTotal.toPlainString(), isToman, isPersian),
                                                style = MaterialTheme.typography.titleSmall,
                                                color = MaterialTheme.colorScheme.primary,
                                            )
                                            Text(
                                                text = "${t("فی", "Unit")}: ${Formatters.formatMoney(line.unitPrice, isToman, isPersian)}",
                                                style = MaterialTheme.typography.labelSmall,
                                                color = sem.textMuted,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }

                    item(key = "settlement") {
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
                                Text(t("تخفیف، مالیات و تسویه", "Discount, VAT & Settlement"), style = MaterialTheme.typography.titleSmall)

                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    OutlinedTextField(
                                        value = invoiceDiscountInput,
                                        onValueChange = { invoiceDiscountInput = it },
                                        label = { Text(t("تخفیف ($unitLabel)", "Discount ($unitLabel)")) },
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                        singleLine = true,
                                        shape = RoundedCornerShape(12.dp),
                                        modifier = Modifier.weight(1.2f),
                                    )
                                    OutlinedTextField(
                                        value = vatPercentInput,
                                        onValueChange = { vatPercentInput = it },
                                        label = { Text(t("مالیات %", "VAT %")) },
                                        enabled = applyVat,
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                        singleLine = true,
                                        shape = RoundedCornerShape(12.dp),
                                        modifier = Modifier.weight(0.7f),
                                    )
                                }

                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(t("اعمال مالیات بر ارزش افزوده", "Apply VAT"), style = MaterialTheme.typography.bodySmall)
                                    Switch(checked = applyVat, onCheckedChange = { applyVat = it })
                                }

                                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    val methods = listOf(
                                        "credit" to t("نسیه / اعتباری", "Credit"),
                                        "cash" to t("نقدی", "Cash"),
                                        "card" to t("کارتخوان", "Card POS"),
                                        "bank" to t("انتقال بانکی", "Bank"),
                                    )
                                    items(methods) { (code, label) ->
                                        FilterChip(
                                            selected = paymentMethod == code,
                                            onClick = { paymentMethod = code },
                                            label = { Text(label) },
                                        )
                                    }
                                }

                                if (paymentMethod != "credit" && vaultChoices.isNotEmpty()) {
                                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        items(vaultChoices, key = { it.first }) { (key, _, label) ->
                                            FilterChip(
                                                selected = selectedVaultKey == key,
                                                onClick = { selectedVaultKey = key },
                                                label = { Text(label) },
                                            )
                                        }
                                    }
                                }

                                OutlinedTextField(
                                    value = description,
                                    onValueChange = { description = it },
                                    label = { Text(t("توضیحات فاکتور", "Invoice Notes")) },
                                    singleLine = true,
                                    shape = RoundedCornerShape(12.dp),
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                        }
                    }
                }

                // Sticky checkout bar
                Surface(
                    tonalElevation = 6.dp,
                    shadowElevation = 8.dp,
                    color = MaterialTheme.colorScheme.surface,
                    border = BorderStroke(1.dp, sem.cardBorder),
                    shape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth(),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column {
                            Text(t("جمع قابل پرداخت", "Grand Total"), style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                            Text(
                                text = Formatters.formatMoney(grandTotalRial.toPlainString(), isToman, isPersian),
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold,
                                color = MaterialTheme.colorScheme.primary,
                            )
                            if (applyVat && taxRial > BigDecimal.ZERO) {
                                Text(
                                    text = "${t("شامل مالیات", "incl. VAT")}: ${Formatters.formatMoney(taxRial.toPlainString(), isToman, isPersian)}",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = sem.textMuted,
                                )
                            }
                        }
                        Spacer(Modifier.width(12.dp))
                        Button(
                            onClick = {
                                if (cart.isEmpty()) {
                                    onMessage(t("لطفاً حداقل یک ردیف به فاکتور اضافه کنید.", "Add at least one item first."))
                                    return@Button
                                }
                                submitting = true
                                val parts = selectedVaultKey.split(":", limit = 2)
                                val vKind = parts.getOrNull(0).orEmpty().ifBlank { "cash" }
                                val vId = parts.getOrNull(1).orEmpty().ifBlank { null }
                                val discRialStr = Formatters.toRialAmount(invoiceDiscountInput, isToman)
                                val vatStr = if (applyVat) Formatters.toAsciiDigits(vatPercentInput) else "0"
                                val snapshotLines = cart.toList()
                                scope.launch {
                                    val res = withContext(Dispatchers.IO) {
                                        HesabixNativeBridge.createInvoiceFull(
                                            kind = kind,
                                            personId = selectedPerson?.id,
                                            documentDate = documentDateIso,
                                            lines = snapshotLines,
                                            invoiceDiscount = discRialStr,
                                            taxPercent = vatStr,
                                            paymentMethod = paymentMethod,
                                            vaultKind = vKind,
                                            vaultId = vId,
                                            description = description.trim(),
                                            faLocale = isPersian,
                                        )
                                    }
                                    submitting = false
                                    when (res) {
                                        is BridgeResult.Ok -> {
                                            cart.clear()
                                            description = ""
                                            invoiceDiscountInput = ""
                                            receiptSheetData = res.data
                                            onRefresh()
                                        }
                                        is BridgeResult.Err -> onMessage(res.message)
                                    }
                                }
                            },
                            enabled = !submitting && cart.isNotEmpty(),
                            shape = RoundedCornerShape(14.dp),
                            modifier = Modifier.height(50.dp),
                        ) {
                            Icon(Icons.Rounded.CheckCircle, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text(if (submitting) t("در حال ثبت…", "Saving…") else t("ثبت و صدور", "Issue"))
                        }
                    }
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (dashboard.recentDocuments.isEmpty()) {
                    item {
                        EmptyStateView(
                            icon = Icons.Rounded.Description,
                            title = t("سندی یافت نشد", "No documents yet"),
                            subtitle = t("فاکتورها و اسناد ثبت‌شده اینجا نمایش داده می‌شوند.", "Issued invoices and documents appear here."),
                        )
                    }
                } else {
                    items(dashboard.recentDocuments, key = { it.id }) { doc ->
                        val isOffline = doc.provisionalCode != null && doc.code == null
                        val codeText = doc.code ?: doc.provisionalCode ?: doc.id.take(8)
                        Surface(
                            onClick = {
                                val text = "${t("سند حسابیکس", "Hesabix Document")}\n" +
                                    "${Formatters.invoiceKindLabel(doc.documentType, isPersian)} ($codeText)\n" +
                                    "${t("تاریخ", "Date")}: ${doc.jalaliDate}\n" +
                                    "${t("مبلغ", "Total")}: ${Formatters.formatMoney(doc.totalDisplay, isToman, isPersian)}"
                                Formatters.shareText(context, t("اشتراک رسید", "Share Receipt"), text)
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
                                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                    Text(
                                        text = doc.description?.takeIf { it.isNotBlank() }
                                            ?: Formatters.invoiceKindLabel(doc.documentType, isPersian),
                                        style = MaterialTheme.typography.titleSmall,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                                            Text(codeText, style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                                        }
                                        Text(
                                            if (isPersian) Formatters.toPersianDigits(doc.jalaliDate) else doc.documentDate,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = sem.textMuted,
                                        )
                                    }
                                }
                                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    Text(
                                        Formatters.formatMoney(doc.totalDisplay, isToman, isPersian),
                                        style = MaterialTheme.typography.titleSmall,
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
    }

    if (showCustomerSheet) {
        CustomerPickerSheet(
            isPersian = isPersian,
            isToman = isToman,
            initialPersons = dashboard.persons,
            onDismiss = { showCustomerSheet = false },
            onSelect = {
                selectedPerson = it
                showCustomerSheet = false
            },
        )
    }

    if (showDateSheet) {
        JalaliDatePickerSheet(
            isPersian = isPersian,
            initialIsoDate = documentDateIso,
            onDismiss = { showDateSheet = false },
            onPicked = { picked ->
                documentDateIso = picked.isoDate
                documentDateJalali = picked.formatted
                showDateSheet = false
            },
        )
    }

    if (showCustomItemSheet) {
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(onDismissRequest = { showCustomItemSheet = false }, sheetState = sheetState) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(t("افزودن ردیف آزاد", "Add Custom Line"), style = MaterialTheme.typography.titleMedium)
                OutlinedTextField(
                    value = customItemName,
                    onValueChange = { customItemName = it },
                    label = { Text(t("شرح کالا یا خدمت", "Item / Service Name")) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = customItemQty,
                        onValueChange = { customItemQty = it },
                        label = { Text(t("تعداد", "Qty")) },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        singleLine = true,
                        modifier = Modifier.weight(0.8f),
                    )
                    OutlinedTextField(
                        value = customItemPrice,
                        onValueChange = { customItemPrice = it },
                        label = { Text(t("قیمت واحد ($unitLabel)", "Unit Price ($unitLabel)")) },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        singleLine = true,
                        modifier = Modifier.weight(1.2f),
                    )
                }
                Button(
                    onClick = {
                        val name = customItemName.trim()
                        val priceRial = Formatters.toRialAmount(customItemPrice, isToman)
                        val qty = Formatters.parseBigDecimalOrZero(customItemQty)
                        if (name.isEmpty() || qty <= BigDecimal.ZERO) {
                            onMessage(t("نام و تعداد معتبر وارد کنید.", "Enter valid name and quantity."))
                            return@Button
                        }
                        cart.add(
                            InvoiceCartLine(
                                key = "custom-${System.nanoTime()}",
                                productId = null,
                                productName = name,
                                quantity = qty.stripTrailingZeros().toPlainString(),
                                unitPrice = priceRial,
                            ),
                        )
                        customItemName = ""
                        customItemPrice = ""
                        customItemQty = "1"
                        showCustomItemSheet = false
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp),
                ) {
                    Text(t("افزودن به سبد", "Add to Cart"))
                }
            }
        }
    }

    receiptSheetData?.let { receipt ->
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(onDismissRequest = { receiptSheetData = null }, sheetState = sheetState) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(38.dp)
                            .clip(CircleShape)
                            .background(sem.positiveContainer),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Rounded.CheckCircle, contentDescription = null, tint = sem.positive)
                    }
                    Column {
                        Text(t("فاکتور با موفقیت ثبت شد", "Invoice Issued"), style = MaterialTheme.typography.titleMedium)
                        Text(receipt.provisionalCode, style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                    }
                }
                Surface(
                    shape = RoundedCornerShape(14.dp),
                    color = sem.cardElevated,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(
                        modifier = Modifier.padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        ReceiptRow(t("جمع کل", "Subtotal"), Formatters.formatMoney(receipt.subtotal, isToman, isPersian))
                        ReceiptRow(t("تخفیف", "Discount"), Formatters.formatMoney(receipt.discountTotal, isToman, isPersian))
                        ReceiptRow(t("مالیات", "VAT"), Formatters.formatMoney(receipt.taxTotal, isToman, isPersian))
                        HorizontalDivider()
                        ReceiptRow(t("قابل پرداخت", "Total"), Formatters.formatMoney(receipt.totalDisplay, isToman, isPersian), bold = true)
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
                    OutlinedButton(
                        onClick = { receiptSheetData = null },
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Rounded.Close, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text(t("بستن", "Close"))
                    }
                    Button(
                        onClick = {
                            Formatters.shareText(context, t("رسید فاکتور", "Invoice Receipt"), receipt.receipt)
                        },
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Rounded.Share, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text(t("اشتراک‌گذاری", "Share"))
                    }
                }
            }
        }
    }
}

@Composable
private fun ReceiptRow(label: String, value: String, bold: Boolean = false) {
    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, style = if (bold) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodySmall)
        Text(value, style = if (bold) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodySmall, fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CustomerPickerSheet(
    isPersian: Boolean,
    isToman: Boolean,
    initialPersons: List<PersonItem>,
    onDismiss: () -> Unit,
    onSelect: (PersonItem?) -> Unit,
) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var query by remember { mutableStateOf("") }
    var results by remember { mutableStateOf(initialPersons) }

    LaunchedEffect(query, initialPersons) {
        if (query.isBlank()) {
            results = initialPersons
        } else {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.searchPersonsFull(query.trim()) }
            if (res is BridgeResult.Ok) results = res.data
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("انتخاب طرف حساب", "Select Party"), style = MaterialTheme.typography.titleMedium)
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text(t("جستجو با نام یا کد…", "Search name or code…")) },
                leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            TextButton(onClick = { onSelect(null) }) {
                Text(t("مشتری عمومی (بدون ثبت شخص)", "Walk-in Customer"))
            }
            LazyColumn(
                modifier = Modifier.height(260.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                items(results, key = { it.id }) { person ->
                    Surface(
                        shape = RoundedCornerShape(12.dp),
                        color = sem.cardElevated,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { onSelect(person) },
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(12.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column {
                                Text(person.aliasName, style = MaterialTheme.typography.titleSmall)
                                Text(person.code, style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                            }
                            Text(
                                Formatters.formatMoney(person.balance, isToman, isPersian),
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.primary,
                            )
                        }
                    }
                }
            }
        }
    }
}
