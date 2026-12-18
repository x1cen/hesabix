package ir.hesabix.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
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
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.DashboardSnapshot
import ir.hesabix.app.bridge.HesabixNativeBridge
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun AuthVaultScreen(
    isPersian: Boolean,
    vaultBaseDir: String,
    vaultOpen: Boolean,
    serverUrl: String,
    onServerUrlChange: (String) -> Unit,
    accessToken: String,
    onAccessTokenChange: (String) -> Unit,
    onVaultOpened: (DashboardSnapshot) -> Unit,
    onVaultWiped: () -> Unit,
    onRefresh: () -> Unit,
    onMessage: (String) -> Unit,
) {
    fun t(fa: String, en: String): String = if (isPersian) fa else en
    var passphrase by remember { mutableStateOf("") }
    var slot by remember { mutableStateOf("default-business") }
    var pinInput by remember { mutableStateOf("") }
    var pendingWipeConfirm by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            text = t("خزانه رمزنگاری‌شده SQLCipher و اتصال سرور", "Encrypted SQLCipher Vault & Sync"),
            style = MaterialTheme.typography.headlineSmall,
        )
        OutlinedTextField(
            value = passphrase,
            onValueChange = { passphrase = it },
            label = { Text(t("رمز خزانه (حداقل ۶ کاراکتر)", "Vault passphrase (6+ chars)")) },
            visualTransformation = PasswordVisualTransformation(),
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = slot,
            onValueChange = { slot = it },
            label = { Text(t("شناسه کسب‌وکار محلی", "Business slot")) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Button(
            onClick = {
                scope.launch {
                    val res = withContext(Dispatchers.IO) {
                        HesabixNativeBridge.openVault(vaultBaseDir, passphrase, slot)
                    }
                    when (res) {
                        is BridgeResult.Ok -> {
                            onMessage(t("خزانه SQLCipher باز شد.", "SQLCipher vault unlocked."))
                            onVaultOpened(res.data)
                        }
                        is BridgeResult.Err -> onMessage(res.message)
                    }
                }
            },
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(t("باز کردن / ساخت خزانه امن", "Open / Create Encrypted Vault"))
        }

        OutlinedTextField(
            value = serverUrl,
            onValueChange = onServerUrlChange,
            label = { Text(t("آدرس سرور HTTPS", "HTTPS Server URL")) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = accessToken,
            onValueChange = onAccessTokenChange,
            label = { Text(t("توکن دسترسی Bearer", "Bearer Access Token")) },
            visualTransformation = PasswordVisualTransformation(),
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        if (vaultOpen) {
            OutlinedTextField(
                value = pinInput,
                onValueChange = { pinInput = it },
                label = { Text(t("تنظیم رمز قفل محلی Argon2id", "Set Argon2id PIN")) },
                visualTransformation = PasswordVisualTransformation(),
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedButton(
                onClick = {
                    scope.launch {
                        val res = withContext(Dispatchers.IO) {
                            HesabixNativeBridge.setPin(pinInput)
                        }
                        when (res) {
                            is BridgeResult.Ok -> {
                                pinInput = ""
                                onRefresh()
                            }
                            is BridgeResult.Err -> onMessage(res.message)
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(t("فعال‌سازی قفل PIN", "Set PIN & Lock"))
            }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(
                    onClick = {
                        scope.launch {
                            val check = withContext(Dispatchers.IO) { HesabixNativeBridge.checkLogout() }
                            when (check) {
                                is BridgeResult.Ok -> {
                                    if (check.data.safe) {
                                        withContext(Dispatchers.IO) { HesabixNativeBridge.wipeVault() }
                                        onVaultWiped()
                                        onMessage(t("خزانه محلی پاک شد.", "Vault wiped safely."))
                                    } else {
                                        pendingWipeConfirm = true
                                        onMessage(
                                            t(
                                                "هشدار: ${check.data.pendingOps} عملیات همگام‌نشده وجود دارد!",
                                                "Warning: ${check.data.pendingOps} unsynced ops pending!",
                                            ),
                                        )
                                    }
                                }
                                is BridgeResult.Err -> onMessage(check.message)
                            }
                        }
                    },
                    modifier = Modifier.weight(1f),
                ) {
                    Text(t("خروج ایمن", "Safe Logout"))
                }

                if (pendingWipeConfirm) {
                    Button(
                        onClick = {
                            scope.launch {
                                val res = withContext(Dispatchers.IO) { HesabixNativeBridge.wipeVault() }
                                if (res is BridgeResult.Ok) {
                                    pendingWipeConfirm = false
                                    onVaultWiped()
                                    onMessage(t("خزانه حذف شد.", "Vault wiped."))
                                }
                            }
                        },
                        modifier = Modifier.weight(1f),
                    ) {
                        Text(t("حذف قطعی", "Confirm Wipe"))
                    }
                }
            }
        }
    }
}
