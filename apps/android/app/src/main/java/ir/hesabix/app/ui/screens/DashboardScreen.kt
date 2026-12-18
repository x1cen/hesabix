package ir.hesabix.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.DashboardSnapshot

@Composable
fun DashboardScreen(
    isPersian: Boolean,
    snapshot: DashboardSnapshot?,
    onRefresh: () -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    if (snapshot == null) {
        Column(
            modifier = Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = t(
                    "ابتدا از تب «خزانه» پایگاه‌داده رمزنگاری‌شده SQLCipher را باز کنید.",
                    "Open your encrypted SQLCipher vault from the Vault tab first.",
                ),
                style = MaterialTheme.typography.bodyLarge,
            )
        }
        return
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Column {
                    Text(
                        text = t("داشبورد آفلاین", "Offline Dashboard"),
                        style = MaterialTheme.typography.headlineSmall,
                    )
                    Text(
                        text = "${t("تاریخ شمسی:", "Jalali:")} ${snapshot.jalaliToday}",
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                OutlinedButton(onClick = onRefresh) {
                    Text(t("بروزرسانی", "Refresh"))
                }
            }
        }

        item {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                KpiCard(t("اشخاص", "Persons"), snapshot.personsCount, Modifier.weight(1f))
                KpiCard(t("کالاها", "Products"), snapshot.productsCount, Modifier.weight(1f))
                KpiCard(t("اسناد", "Docs"), snapshot.documentsCount, Modifier.weight(1f))
            }
        }

        item {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                KpiCard(t("در صف همگام‌سازی", "Pending Sync"), snapshot.pendingOps, Modifier.weight(1f))
                KpiCard(t("تعارض‌های باز", "Conflicts"), snapshot.openConflicts, Modifier.weight(1f))
            }
        }

        item {
            Text(
                text = t("آخرین اسناد محلی", "Recent Local Documents"),
                style = MaterialTheme.typography.titleMedium,
            )
        }

        items(snapshot.recentDocuments) { doc ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(12.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                            Text(
                                text = doc.code ?: doc.provisionalCode ?: doc.id.take(8),
                                style = MaterialTheme.typography.titleSmall,
                            )
                        }
                        Text(
                            text = doc.documentDate,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
                            Text(
                                text = doc.totalDisplay,
                                style = MaterialTheme.typography.titleSmall,
                            )
                        }
                        AssistChip(
                            onClick = {},
                            label = {
                                Text(
                                    if (doc.provisionalCode != null && doc.code == null) {
                                        t("موقت آفلاین", "OFFLINE")
                                    } else {
                                        doc.syncState
                                    },
                                )
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun KpiCard(label: String, value: Long, modifier: Modifier = Modifier) {
    Card(modifier = modifier) {
        Column(modifier = Modifier.padding(12.dp)) {
            Text(text = label, style = MaterialTheme.typography.labelMedium)
            Text(
                text = value.toString(),
                style = MaterialTheme.typography.headlineSmall,
                color = MaterialTheme.colorScheme.primary,
            )
        }
    }
}
