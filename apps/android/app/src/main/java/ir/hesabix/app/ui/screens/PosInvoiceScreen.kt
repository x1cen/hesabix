package ir.hesabix.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.bridge.InvoiceCreated
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun PosInvoiceScreen(
    isPersian: Boolean,
    onMessage: (String) -> Unit,
    onChanged: () -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    var description by remember { mutableStateOf("") }
    var amount by remember { mutableStateOf("") }
    var lastInvoice by remember { mutableStateOf<InvoiceCreated?>(null) }
    val scope = rememberCoroutineScope()

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = t("فروش سریع و فاکتور آفلاین", "Quick Sale & Offline Invoice"),
            style = MaterialTheme.typography.headlineSmall,
        )
        OutlinedTextField(
            value = description,
            onValueChange = { description = it },
            label = { Text(t("شرح فاکتور", "Description")) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = amount,
            onValueChange = { amount = it },
            label = { Text(t("مبلغ کل (مثلاً ۱۲۵۰۰۰)", "Total amount (exact Decimal)")) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Button(
            onClick = {
                scope.launch {
                    val res = withContext(Dispatchers.IO) {
                        HesabixNativeBridge.createInvoice("", description, amount, "0", isPersian)
                    }
                    when (res) {
                        is BridgeResult.Ok -> {
                            lastInvoice = res.data
                            amount = ""
                            description = ""
                            onMessage(
                                "${t("فاکتور موقت ثبت شد:", "Offline invoice posted:")} ${res.data.provisionalCode}",
                            )
                            onChanged()
                        }
                        is BridgeResult.Err -> onMessage(res.message)
                    }
                }
            },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(t("ثبت فاکتور آفلاین (با کد OFF-...)", "Post Offline Invoice (OFF-...)"))
        }

        lastInvoice?.let { inv ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        text = t("رسید آفلاین صادر شد", "Offline Receipt Issued"),
                        style = MaterialTheme.typography.titleMedium,
                    )
                    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                        AssistChip(onClick = {}, label = { Text(inv.provisionalCode) })
                        Text(text = "Total: ${inv.totalDisplay}")
                    }
                    Text(text = inv.receipt, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
