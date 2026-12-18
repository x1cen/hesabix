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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.DashboardSnapshot
import ir.hesabix.app.bridge.HesabixNativeBridge
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun LedgerSyncScreen(
    isPersian: Boolean,
    snapshot: DashboardSnapshot?,
    onMessage: (String) -> Unit,
    onChanged: () -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    var debit by remember { mutableStateOf("") }
    var credit by remember { mutableStateOf("") }
    var journalResult by remember { mutableStateOf("") }
    var csvPreview by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Text(
                text = t("کنترل تراز سند دوطرفه و تعارض‌ها", "Double-Entry Ledger & Conflict Queue"),
                style = MaterialTheme.typography.headlineSmall,
            )
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = debit,
                    onValueChange = { debit = it },
                    label = { Text(t("بدهکار", "Debit")) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                OutlinedTextField(
                    value = credit,
                    onValueChange = { credit = it },
                    label = { Text(t("بستانکار", "Credit")) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = {
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                HesabixNativeBridge.validateJournal(debit, credit)
                            }
                            journalResult = when (res) {
                                is BridgeResult.Ok -> t(
                                    "سند تراز است (${res.data.first} = ${res.data.second})",
                                    "Balanced (${res.data.first} = ${res.data.second})",
                                )
                                is BridgeResult.Err -> "Error: ${res.message}"
                            }
                        }
                    },
                    modifier = Modifier.weight(1f),
                ) {
                    Text(t("بررسی تراز", "Check Balance"))
                }
                OutlinedButton(
                    onClick = {
                        scope.launch {
                            val res = withContext(Dispatchers.IO) { HesabixNativeBridge.exportCsv() }
                            when (res) {
                                is BridgeResult.Ok -> {
                                    csvPreview = res.data.second
                                    onMessage(t("CSV امن تولید شد:", "Formula-safe CSV ready:") + " ${res.data.first}")
                                }
                                is BridgeResult.Err -> onMessage(res.message)
                            }
                        }
                    },
                    modifier = Modifier.weight(1f),
                ) {
                    Text(t("خروجی CSV امن", "Safe CSV"))
                }
            }
        }
        if (journalResult.isNotEmpty()) {
            item { Text(journalResult, color = MaterialTheme.colorScheme.primary) }
        }
        if (csvPreview.isNotEmpty()) {
            item {
                Card(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        text = csvPreview.take(800),
                        modifier = Modifier.padding(12.dp),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }

        item {
            Text(
                text = t("صف بررسی تعارض‌های همگام‌سازی", "Quarantined Sync Conflicts"),
                style = MaterialTheme.typography.titleMedium,
            )
        }

        items(snapshot?.conflicts.orEmpty()) { c ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(
                    modifier = Modifier.padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("${c.entityType} / ${c.entityId}", style = MaterialTheme.typography.titleSmall)
                    Text(c.message, style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(
                            "accept_server" to "Accept Server",
                            "rebase_and_resubmit" to "Resubmit",
                            "export_payload" to "Export",
                        ).forEach { (strategy, label) ->
                            OutlinedButton(
                                onClick = {
                                    scope.launch {
                                        val res = withContext(Dispatchers.IO) {
                                            HesabixNativeBridge.resolveConflict(c.id, strategy)
                                        }
                                        when (res) {
                                            is BridgeResult.Ok -> {
                                                onMessage(t("تعارض حل شد.", "Conflict resolved."))
                                                onChanged()
                                            }
                                            is BridgeResult.Err -> onMessage(res.message)
                                        }
                                    }
                                },
                            ) {
                                Text(label)
                            }
                        }
                    }
                }
            }
        }
    }
}
