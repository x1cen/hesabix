package ir.hesabix.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.DashboardSnapshot
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.PersonItem
import ir.hesabix.app.bridge.ProductItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun CatalogScreen(
    isPersian: Boolean,
    snapshot: DashboardSnapshot?,
    onMessage: (String) -> Unit,
    onChanged: () -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    var tab by remember { mutableIntStateOf(0) }
    var search by remember { mutableStateOf("") }
    var personCode by remember { mutableStateOf("") }
    var personName by remember { mutableStateOf("") }
    var personPhone by remember { mutableStateOf("") }
    var productCode by remember { mutableStateOf("") }
    var productName by remember { mutableStateOf("") }
    var productPrice by remember { mutableStateOf("") }
    var filteredPersons by remember(snapshot) { mutableStateOf<List<PersonItem>>(snapshot?.persons.orEmpty()) }
    var filteredProducts by remember(snapshot) { mutableStateOf<List<ProductItem>>(snapshot?.products.orEmpty()) }
    val scope = rememberCoroutineScope()

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        TabRow(selectedTabIndex = tab) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text(t("اشخاص", "Persons")) })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text(t("کالاها", "Products")) })
        }

        OutlinedTextField(
            value = search,
            onValueChange = { q ->
                search = q
                scope.launch {
                    if (tab == 0) {
                        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.searchPersons(q) }
                        if (res is BridgeResult.Ok) filteredPersons = res.data
                    } else {
                        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.searchProducts(q) }
                        if (res is BridgeResult.Ok) filteredProducts = res.data
                    }
                }
            },
            label = { Text(t("جستجوی سریع FTS5 (نیم‌فاصله‌دوست)", "Fast FTS5 search")) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        if (tab == 0) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = personCode,
                    onValueChange = { personCode = it },
                    label = { Text(t("کد", "Code")) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                OutlinedTextField(
                    value = personName,
                    onValueChange = { personName = it },
                    label = { Text(t("نام", "Name")) },
                    singleLine = true,
                    modifier = Modifier.weight(2f),
                )
            }
            OutlinedTextField(
                value = personPhone,
                onValueChange = { personPhone = it },
                label = { Text(t("تلفن", "Phone")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Button(
                onClick = {
                    scope.launch {
                        val res = withContext(Dispatchers.IO) {
                            HesabixNativeBridge.createPerson(personCode, personName, personPhone)
                        }
                        when (res) {
                            is BridgeResult.Ok -> {
                                personCode = ""
                                personName = ""
                                personPhone = ""
                                onMessage(t("شخص به‌صورت آفلاین ثبت شد.", "Person saved offline."))
                                onChanged()
                            }
                            is BridgeResult.Err -> onMessage(res.message)
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(t("ثبت آفلاین شخص", "Add Offline Person"))
            }

            LazyColumn(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(filteredPersons) { p ->
                    Card(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(12.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text("${p.code} — ${p.aliasName}")
                            Text(p.syncState)
                        }
                    }
                }
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = productCode,
                    onValueChange = { productCode = it },
                    label = { Text(t("کد کالا", "SKU")) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                OutlinedTextField(
                    value = productPrice,
                    onValueChange = { productPrice = it },
                    label = { Text(t("قیمت (ارقام فارسی/انگلیسی)", "Price")) },
                    singleLine = true,
                    modifier = Modifier.weight(1.5f),
                )
            }
            OutlinedTextField(
                value = productName,
                onValueChange = { productName = it },
                label = { Text(t("نام کالا / خدمت", "Product Name")) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Button(
                onClick = {
                    scope.launch {
                        val res = withContext(Dispatchers.IO) {
                            HesabixNativeBridge.createProduct(productCode, productName, productPrice)
                        }
                        when (res) {
                            is BridgeResult.Ok -> {
                                productCode = ""
                                productName = ""
                                productPrice = ""
                                onMessage(t("کالا به‌صورت آفلاین ثبت شد.", "Product saved offline."))
                                onChanged()
                            }
                            is BridgeResult.Err -> onMessage(res.message)
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(t("ثبت آفلاین کالا", "Add Offline Product"))
            }

            LazyColumn(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(filteredProducts) { p ->
                    Card(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(12.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text("${p.code} — ${p.name}")
                            Text(p.salePrice)
                        }
                    }
                }
            }
        }
    }
}
