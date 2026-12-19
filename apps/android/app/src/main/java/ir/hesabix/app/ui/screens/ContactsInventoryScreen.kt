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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Call
import androidx.compose.material.icons.rounded.Inventory2
import androidx.compose.material.icons.rounded.People
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Sms
import androidx.compose.material.icons.rounded.Warehouse
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.PersonItem
import ir.hesabix.app.bridge.ProductItem
import ir.hesabix.app.ui.components.EmptyStateView
import ir.hesabix.app.ui.components.SectionHeader
import ir.hesabix.app.ui.components.StatusPill
import ir.hesabix.app.ui.theme.LocalHesabixColors
import ir.hesabix.app.util.Formatters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.math.BigDecimal

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ContactsInventoryScreen(
    isPersian: Boolean,
    isToman: Boolean,
    dashboard: FullDashboard,
    initialSubTab: Int = 0,
    onSubTabConsumed: () -> Unit,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    var activeTab by remember { mutableIntStateOf(initialSubTab.coerceIn(0, 2)) }
    LaunchedEffect(initialSubTab) {
        if (initialSubTab in 0..2) {
            activeTab = initialSubTab
            onSubTabConsumed()
        }
    }

    var personQuery by remember { mutableStateOf("") }
    var roleFilter by remember { mutableStateOf("all") }
    var personResults by remember { mutableStateOf(dashboard.persons) }

    var productQuery by remember { mutableStateOf("") }
    var productResults by remember { mutableStateOf(dashboard.products) }

    var showAddPersonSheet by remember { mutableStateOf(false) }
    var showAddProductSheet by remember { mutableStateOf(false) }
    var showAddWarehouseSheet by remember { mutableStateOf(false) }
    var showAddStockDocSheet by remember { mutableStateOf(false) }

    LaunchedEffect(personQuery, dashboard.persons) {
        if (personQuery.isBlank()) {
            personResults = dashboard.persons
        } else {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.searchPersonsFull(personQuery.trim()) }
            if (res is BridgeResult.Ok) personResults = res.data
        }
    }

    LaunchedEffect(productQuery, dashboard.products) {
        if (productQuery.isBlank()) {
            productResults = dashboard.products
        } else {
            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.searchProductsFull(productQuery.trim()) }
            if (res is BridgeResult.Ok) productResults = res.data
        }
    }

    val visiblePersons = remember(personResults, roleFilter) {
        if (roleFilter == "all") personResults
        else personResults.filter { it.roles.contains(roleFilter) }
    }

    Column(modifier = Modifier.fillMaxSize()) {
        PrimaryTabRow(selectedTabIndex = activeTab) {
            Tab(
                selected = activeTab == 0,
                onClick = { activeTab = 0 },
                text = { Text(t("اشخاص", "Contacts")) },
                icon = { Icon(Icons.Rounded.People, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
            Tab(
                selected = activeTab == 1,
                onClick = { activeTab = 1 },
                text = { Text(t("کالا و خدمات", "Catalog")) },
                icon = { Icon(Icons.Rounded.Inventory2, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
            Tab(
                selected = activeTab == 2,
                onClick = { activeTab = 2 },
                text = { Text(t("انبار و حواله", "Warehouse")) },
                icon = { Icon(Icons.Rounded.Warehouse, contentDescription = null, modifier = Modifier.size(18.dp)) },
            )
        }

        when (activeTab) {
            0 -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                item(key = "person_controls") {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            OutlinedTextField(
                                value = personQuery,
                                onValueChange = { personQuery = it },
                                placeholder = { Text(t("جستجوی نام، کد یا تلفن…", "Search name, code, phone…")) },
                                leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                                singleLine = true,
                                shape = RoundedCornerShape(14.dp),
                                modifier = Modifier.weight(1f),
                            )
                            Button(
                                onClick = { showAddPersonSheet = true },
                                shape = RoundedCornerShape(14.dp),
                                modifier = Modifier.height(54.dp),
                            ) {
                                Icon(Icons.Rounded.Add, contentDescription = t("افزودن شخص", "Add contact"))
                            }
                        }
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            listOf(
                                "all" to t("همه", "All"),
                                "customer" to t("مشتری", "Customer"),
                                "supplier" to t("تامین‌کننده", "Supplier"),
                                "employee" to t("کارمند", "Employee"),
                                "shareholder" to t("سهامدار", "Shareholder"),
                            ).forEach { (key, label) ->
                                item(key = key) {
                                    FilterChip(selected = roleFilter == key, onClick = { roleFilter = key }, label = { Text(label) })
                                }
                            }
                        }
                    }
                }

                if (visiblePersons.isEmpty()) {
                    item(key = "persons_empty") {
                        EmptyStateView(
                            icon = Icons.Rounded.People,
                            title = t("شخصی ثبت نشده است", "No contacts found"),
                            subtitle = t("مشتریان، تامین‌کنندگان و کارمندان را با مانده حساب ثبت کنید.", "Add customers, suppliers, and staff with live balances."),
                            actionLabel = t("افزودن شخص", "Add Contact"),
                            onAction = { showAddPersonSheet = true },
                        )
                    }
                } else {
                    items(visiblePersons, key = { it.id }) { person ->
                        PersonRowCard(
                            person = person,
                            isPersian = isPersian,
                            isToman = isToman,
                            onCall = { person.phone?.let { Formatters.dialPhone(context, it) } },
                            onSms = {
                                person.phone?.let { phone ->
                                    val balStr = Formatters.formatMoney(person.balance, isToman, isPersian)
                                    val msg = t(
                                        "سلام ${person.aliasName} عزیز، یادآوری مانده حساب در ${dashboard.businessName}: $balStr",
                                        "Hello ${person.aliasName}, friendly balance reminder from ${dashboard.businessName}: $balStr",
                                    )
                                    Formatters.composeSms(context, phone, msg)
                                }
                            },
                        )
                    }
                }
            }

            1 -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                item(key = "prod_controls") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        OutlinedTextField(
                            value = productQuery,
                            onValueChange = { productQuery = it },
                            placeholder = { Text(t("جستجوی نام، کد یا بارکد…", "Search name, code, barcode…")) },
                            leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                            singleLine = true,
                            shape = RoundedCornerShape(14.dp),
                            modifier = Modifier.weight(1f),
                        )
                        Button(
                            onClick = { showAddProductSheet = true },
                            shape = RoundedCornerShape(14.dp),
                            modifier = Modifier.height(54.dp),
                        ) {
                            Icon(Icons.Rounded.Add, contentDescription = t("افزودن کالا", "Add item"))
                        }
                    }
                }

                if (productResults.isEmpty()) {
                    item(key = "prod_empty") {
                        EmptyStateView(
                            icon = Icons.Rounded.Inventory2,
                            title = t("کالا یا خدمتی ثبت نشده", "No items found"),
                            subtitle = t("کالاها را با بارکد، قیمت خرید/فروش و حداقل موجودی اضافه کنید.", "Add products or services with prices and stock thresholds."),
                            actionLabel = t("افزودن کالا", "Add Item"),
                            onAction = { showAddProductSheet = true },
                        )
                    }
                } else {
                    items(productResults, key = { it.id }) { prod ->
                        ProductRowCard(prod, isPersian, isToman)
                    }
                }
            }

            else -> LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                item(key = "wh_actions") {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        OutlinedButton(onClick = { showAddWarehouseSheet = true }, modifier = Modifier.weight(1f)) {
                            Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(t("انبار جدید", "New Warehouse"))
                        }
                        Button(
                            onClick = { showAddStockDocSheet = true },
                            enabled = dashboard.products.isNotEmpty(),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(t("سند انبار", "Stock Doc"))
                        }
                    }
                }

                item(key = "wh_header") { SectionHeader(t("انبارهای فعال", "Active Warehouses")) }
                items(dashboard.warehouses, key = { it.id }) { wh ->
                    Surface(
                        shape = RoundedCornerShape(14.dp),
                        color = MaterialTheme.colorScheme.surface,
                        border = BorderStroke(1.dp, sem.cardBorder),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            modifier = Modifier.padding(14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Icon(Icons.Rounded.Warehouse, contentDescription = null, tint = sem.info)
                            Column {
                                Text(wh.name, style = MaterialTheme.typography.titleSmall)
                                Text(wh.code, style = MaterialTheme.typography.labelSmall, color = sem.textMuted)
                            }
                        }
                    }
                }

                item(key = "wh_docs_header") { SectionHeader(t("رسیدها و حواله‌های انبار", "Stock Documents")) }
                if (dashboard.warehouseDocs.isEmpty()) {
                    item(key = "wh_docs_empty") {
                        EmptyStateView(
                            icon = Icons.Rounded.Warehouse,
                            title = t("سند انباری ثبت نشده", "No stock documents yet"),
                            subtitle = t("رسید ورود، حواله خروج، انتقال و تعدیل موجودی را ثبت کنید.", "Post receipts, issues, transfers, and stock adjustments."),
                        )
                    }
                } else {
                    items(dashboard.warehouseDocs, key = { it.id }) { doc ->
                        val typeFa = when (doc.docType) {
                            "receipt" -> t("رسید ورود", "Receipt")
                            "issue" -> t("حواله خروج", "Issue")
                            "transfer" -> t("انتقال", "Transfer")
                            else -> t("تعدیل", "Adjustment")
                        }
                        val tint = if (doc.docType == "receipt") sem.positive else if (doc.docType == "issue") sem.negative else sem.info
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
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(doc.productName, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        listOfNotNull(typeFa, doc.provisionalCode, if (isPersian) Formatters.toPersianDigits(doc.jalaliDate) else doc.documentDate).joinToString(" • "),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = sem.textMuted,
                                    )
                                }
                                Text(
                                    Formatters.formatCompactDecimal(doc.quantity, isPersian),
                                    style = MaterialTheme.typography.titleSmall,
                                    color = tint,
                                    fontWeight = FontWeight.Bold,
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    if (showAddPersonSheet) {
        AddPersonSheet(isPersian, isToman, { showAddPersonSheet = false }) { name, roles, phone, nid, addr, openingRial ->
            scope.launch {
                val res = withContext(Dispatchers.IO) {
                    HesabixNativeBridge.createPersonFull(name, roles, phone, nid, addr, openingRial)
                }
                when (res) {
                    is BridgeResult.Ok -> {
                        showAddPersonSheet = false
                        onMessage(t("شخص جدید ثبت شد.", "Contact added."))
                        onRefresh()
                    }
                    is BridgeResult.Err -> onMessage(res.message)
                }
            }
        }
    }

    if (showAddProductSheet) {
        AddProductSheet(isPersian, isToman, { showAddProductSheet = false }) { name, itemType, saleRial, buyRial, barcode, unit, cat, initQty, minQty ->
            scope.launch {
                val res = withContext(Dispatchers.IO) {
                    HesabixNativeBridge.createProductFull(name, itemType, saleRial, buyRial, barcode, unit, cat, initQty, minQty)
                }
                when (res) {
                    is BridgeResult.Ok -> {
                        showAddProductSheet = false
                        onMessage(t("کالا/خدمت ثبت شد.", "Item added."))
                        onRefresh()
                    }
                    is BridgeResult.Err -> onMessage(res.message)
                }
            }
        }
    }

    if (showAddWarehouseSheet) {
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        var whName by remember { mutableStateOf("") }
        ModalBottomSheet(onDismissRequest = { showAddWarehouseSheet = false }, sheetState = sheetState) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(t("ثبت انبار جدید", "New Warehouse"), style = MaterialTheme.typography.titleMedium)
                OutlinedTextField(value = whName, onValueChange = { whName = it }, label = { Text(t("نام انبار", "Warehouse Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Button(
                    onClick = {
                        scope.launch {
                            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.createWarehouse(whName.trim()) }
                            when (res) {
                                is BridgeResult.Ok -> {
                                    showAddWarehouseSheet = false
                                    onMessage(t("انبار ثبت شد.", "Warehouse created."))
                                    onRefresh()
                                }
                                is BridgeResult.Err -> onMessage(res.message)
                            }
                        }
                    },
                    enabled = whName.isNotBlank(),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(48.dp),
                ) {
                    Text(t("ذخیره انبار", "Save Warehouse"))
                }
            }
        }
    }

    if (showAddStockDocSheet) {
        AddWarehouseDocSheet(isPersian, isToman, dashboard, { showAddStockDocSheet = false }) { docType, prodId, qty, costRial, notes ->
            scope.launch {
                val res = withContext(Dispatchers.IO) {
                    HesabixNativeBridge.createWarehouseDoc(docType, prodId, qty, costRial, dashboard.isoToday, notes)
                }
                when (res) {
                    is BridgeResult.Ok -> {
                        showAddStockDocSheet = false
                        onMessage(t("سند انبار ثبت شد (${res.data})", "Stock doc saved (${res.data})"))
                        onRefresh()
                    }
                    is BridgeResult.Err -> onMessage(res.message)
                }
            }
        }
    }
}

@Composable
private fun PersonRowCard(
    person: PersonItem,
    isPersian: Boolean,
    isToman: Boolean,
    onCall: () -> Unit,
    onSms: () -> Unit,
) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val bal = Formatters.parseBigDecimalOrZero(person.balance)
    val balColor = when {
        bal > BigDecimal.ZERO -> sem.positive
        bal < BigDecimal.ZERO -> sem.negative
        else -> sem.textMuted
    }
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, sem.cardBorder),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(42.dp)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.primaryContainer),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    person.aliasName.take(1).uppercase(),
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                )
            }
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(person.aliasName, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    listOfNotNull(person.code, person.phone).joinToString(" • "),
                    style = MaterialTheme.typography.labelSmall,
                    color = sem.textMuted,
                )
                Text(
                    text = when {
                        bal > BigDecimal.ZERO -> "${t("بدهکار", "Owes us")}: ${Formatters.formatMoney(bal.toPlainString(), isToman, isPersian)}"
                        bal < BigDecimal.ZERO -> "${t("بستانکار", "We owe")}: ${Formatters.formatMoney(bal.abs().toPlainString(), isToman, isPersian)}"
                        else -> t("تسویه", "Settled")
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = balColor,
                )
            }
            if (!person.phone.isNullOrBlank()) {
                Row {
                    IconButton(onClick = onCall, modifier = Modifier.size(34.dp)) {
                        Icon(Icons.Rounded.Call, contentDescription = t("تماس", "Call"), tint = sem.positive, modifier = Modifier.size(18.dp))
                    }
                    IconButton(onClick = onSms, modifier = Modifier.size(34.dp)) {
                        Icon(Icons.Rounded.Sms, contentDescription = t("یادآوری پیامکی", "SMS Reminder"), tint = sem.info, modifier = Modifier.size(18.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun ProductRowCard(prod: ProductItem, isPersian: Boolean, isToman: Boolean) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val stock = Formatters.parseBigDecimalOrZero(prod.stockQty)
    val minStock = Formatters.parseBigDecimalOrZero(prod.minStock)
    val isLow = prod.itemType == "product" && minStock > BigDecimal.ZERO && stock <= minStock

    Surface(
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, if (isLow) sem.warning.copy(alpha = 0.6f) else sem.cardBorder),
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
                Text(prod.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    listOfNotNull(prod.code, prod.categoryName, prod.barcode).joinToString(" • "),
                    style = MaterialTheme.typography.labelSmall,
                    color = sem.textMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (prod.itemType == "product") {
                        StatusPill(
                            label = "${t("موجودی", "Qty")}: ${Formatters.formatCompactDecimal(prod.stockQty, isPersian)} ${prod.unit}",
                            containerColor = if (isLow) sem.warningContainer else sem.cardElevated,
                            contentColor = if (isLow) sem.warning else sem.textMuted,
                        )
                    } else {
                        StatusPill(t("خدمت", "Service"), sem.infoContainer, sem.info)
                    }
                }
            }
            Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    Formatters.formatMoney(prod.salePrice, isToman, isPersian),
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.primary,
                    fontWeight = FontWeight.Bold,
                )
                val buy = Formatters.parseBigDecimalOrZero(prod.purchasePrice)
                if (buy > BigDecimal.ZERO) {
                    Text(
                        "${t("خرید", "Cost")}: ${Formatters.formatMoney(prod.purchasePrice, isToman, isPersian)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = sem.textMuted,
                    )
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddPersonSheet(
    isPersian: Boolean,
    isToman: Boolean,
    onDismiss: () -> Unit,
    onSave: (name: String, roles: List<String>, phone: String, nationalId: String, address: String, openingRial: String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by remember { mutableStateOf("") }
    var phone by remember { mutableStateOf("") }
    var nationalId by remember { mutableStateOf("") }
    var address by remember { mutableStateOf("") }
    var opening by remember { mutableStateOf("") }
    var role by remember { mutableStateOf("customer") }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("ثبت شخص جدید", "Add Contact"), style = MaterialTheme.typography.titleMedium)
            LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf("customer" to t("مشتری", "Customer"), "supplier" to t("تامین‌کننده", "Supplier"), "employee" to t("کارمند", "Employee"), "shareholder" to t("سهامدار", "Shareholder")).forEach { (r, l) ->
                    item { FilterChip(selected = role == r, onClick = { role = r }, label = { Text(l) }) }
                }
            }
            OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(t("نام و نام خانوادگی / شرکت", "Full Name / Company")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = phone, onValueChange = { phone = it }, label = { Text(t("تلفن", "Phone")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Phone), singleLine = true, modifier = Modifier.weight(1f))
                OutlinedTextField(value = nationalId, onValueChange = { nationalId = it }, label = { Text(t("کد ملی / شناسه", "National ID")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), singleLine = true, modifier = Modifier.weight(1f))
            }
            OutlinedTextField(value = address, onValueChange = { address = it }, label = { Text(t("آدرس", "Address")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = opening, onValueChange = { opening = it }, label = { Text(t("مانده اولیه ($unitLabel)", "Opening Balance ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(
                onClick = { if (name.isNotBlank()) onSave(name.trim(), listOf(role), phone.trim(), nationalId.trim(), address.trim(), Formatters.toRialAmount(opening, isToman)) },
                enabled = name.isNotBlank(),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(t("ذخیره شخص", "Save Contact"))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddProductSheet(
    isPersian: Boolean,
    isToman: Boolean,
    onDismiss: () -> Unit,
    onSave: (name: String, itemType: String, saleRial: String, buyRial: String, barcode: String, unit: String, category: String, initQty: String, minQty: String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by remember { mutableStateOf("") }
    var itemType by remember { mutableStateOf("product") }
    var salePrice by remember { mutableStateOf("") }
    var buyPrice by remember { mutableStateOf("") }
    var barcode by remember { mutableStateOf("") }
    var unit by remember { mutableStateOf(if (isPersian) "عدد" else "pcs") }
    var category by remember { mutableStateOf("") }
    var initQty by remember { mutableStateOf("0") }
    var minQty by remember { mutableStateOf("0") }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("افزودن کالا یا خدمت", "Add Product / Service"), style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = itemType == "product", onClick = { itemType = "product" }, label = { Text(t("کالا", "Product")) })
                FilterChip(selected = itemType == "service", onClick = { itemType = "service" }, label = { Text(t("خدمت", "Service")) })
            }
            OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(t("نام کالا / خدمت", "Item Name")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = salePrice, onValueChange = { salePrice = it }, label = { Text(t("قیمت فروش ($unitLabel)", "Sale ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(1f))
                OutlinedTextField(value = buyPrice, onValueChange = { buyPrice = it }, label = { Text(t("قیمت خرید ($unitLabel)", "Cost ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(1f))
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = unit, onValueChange = { unit = it }, label = { Text(t("واحد", "Unit")) }, singleLine = true, modifier = Modifier.weight(0.8f))
                OutlinedTextField(value = category, onValueChange = { category = it }, label = { Text(t("دسته‌بندی", "Category")) }, singleLine = true, modifier = Modifier.weight(1.2f))
            }
            OutlinedTextField(value = barcode, onValueChange = { barcode = it }, label = { Text(t("بارکد (اختیاری)", "Barcode")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            if (itemType == "product") {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = initQty, onValueChange = { initQty = it }, label = { Text(t("موجودی اولیه", "Initial Qty")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(1f))
                    OutlinedTextField(value = minQty, onValueChange = { minQty = it }, label = { Text(t("هشدار حداقل", "Min Stock")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(1f))
                }
            }
            Button(
                onClick = {
                    if (name.isNotBlank()) {
                        onSave(
                            name.trim(),
                            itemType,
                            Formatters.toRialAmount(salePrice, isToman),
                            Formatters.toRialAmount(buyPrice, isToman),
                            barcode.trim(),
                            unit.trim().ifBlank { "عدد" },
                            category.trim(),
                            Formatters.toAsciiDigits(initQty.ifBlank { "0" }),
                            Formatters.toAsciiDigits(minQty.ifBlank { "0" }),
                        )
                    }
                },
                enabled = name.isNotBlank(),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(t("ذخیره کالا / خدمت", "Save Item"))
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddWarehouseDocSheet(
    isPersian: Boolean,
    isToman: Boolean,
    dashboard: FullDashboard,
    onDismiss: () -> Unit,
    onSave: (docType: String, productId: String, qty: String, costRial: String, notes: String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    val unitLabel = if (isToman) t("تومان", "IRT") else t("ریال", "IRR")
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var docType by remember { mutableStateOf("receipt") }
    var selectedProductId by remember { mutableStateOf(dashboard.products.firstOrNull()?.id.orEmpty()) }
    var qty by remember { mutableStateOf("1") }
    var cost by remember { mutableStateOf("") }
    var notes by remember { mutableStateOf("") }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(t("ثبت سند انبار", "New Stock Document"), style = MaterialTheme.typography.titleMedium)
            LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf("receipt" to t("رسید ورود", "Receipt"), "issue" to t("حواله خروج", "Issue"), "transfer" to t("انتقال", "Transfer"), "adjustment" to t("تعدیل", "Adjust")).forEach { (k, l) ->
                    item { FilterChip(selected = docType == k, onClick = { docType = k }, label = { Text(l) }) }
                }
            }
            Text(t("کالا", "Product"), style = MaterialTheme.typography.labelSmall)
            LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                items(dashboard.products.take(20), key = { it.id }) { p ->
                    FilterChip(selected = selectedProductId == p.id, onClick = { selectedProductId = p.id }, label = { Text(p.name) })
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = qty, onValueChange = { qty = it }, label = { Text(t("تعداد", "Qty")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(0.9f))
                OutlinedTextField(value = cost, onValueChange = { cost = it }, label = { Text(t("بهای واحد ($unitLabel)", "Unit Cost ($unitLabel)")) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), singleLine = true, modifier = Modifier.weight(1.1f))
            }
            OutlinedTextField(value = notes, onValueChange = { notes = it }, label = { Text(t("توضیحات", "Notes")) }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(
                onClick = {
                    val q = Formatters.parseBigDecimalOrZero(qty)
                    if (selectedProductId.isNotBlank() && q > BigDecimal.ZERO) {
                        onSave(docType, selectedProductId, q.stripTrailingZeros().toPlainString(), Formatters.toRialAmount(cost, isToman), notes.trim())
                    }
                },
                enabled = selectedProductId.isNotBlank(),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
            ) {
                Text(t("ثبت سند انبار", "Post Stock Document"))
            }
        }
    }
}
