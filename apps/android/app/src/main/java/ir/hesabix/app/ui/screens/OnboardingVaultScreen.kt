package ir.hesabix.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AccountBalanceWallet
import androidx.compose.material.icons.rounded.Business
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import ir.hesabix.app.bridge.BridgeResult
import ir.hesabix.app.bridge.FullDashboard
import ir.hesabix.app.bridge.HesabixNativeBridge
import ir.hesabix.app.ui.components.BrandLogoBadge
import ir.hesabix.app.ui.theme.LocalHesabixColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun OnboardingVaultScreen(
    isPersian: Boolean,
    vaultBaseDir: String,
    initialSlot: String,
    brandName: String,
    brandLogoBase64: String?,
    serverUrl: String,
    onServerUrlChange: (String) -> Unit,
    onBrandingFetched: (serverUrl: String, brandName: String, logoMime: String?, logoBase64: String?) -> Unit,
    onToggleLang: () -> Unit,
    onVaultOpened: (FullDashboard, String) -> Unit,
    onMessage: (String) -> Unit,
) {
    val sem = LocalHesabixColors.current
    fun t(fa: String, en: String): String = if (isPersian) fa else en

    var passphrase by remember { mutableStateOf("") }
    var showPassword by remember { mutableStateOf(false) }
    var slot by remember { mutableStateOf(initialSlot.ifBlank { "default-business" }) }
    var slots by remember { mutableStateOf(listOf(initialSlot.ifBlank { "default-business" })) }
    var loading by remember { mutableStateOf(false) }
    var fetchingBrand by remember { mutableStateOf(false) }
    var errorMsg by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val effectiveBrand = brandName.ifBlank { t("حسابیکس", "Hesabix") }

    LaunchedEffect(vaultBaseDir) {
        val res = withContext(Dispatchers.IO) { HesabixNativeBridge.listBusinessSlots(vaultBaseDir) }
        if (res is BridgeResult.Ok && res.data.isNotEmpty()) {
            slots = res.data
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                BrandLogoBadge(
                    logoBase64 = brandLogoBase64,
                    brandName = effectiveBrand,
                    size = 44.dp,
                    cornerRadius = 14.dp,
                )
                Column {
                    Text(effectiveBrand, style = MaterialTheme.typography.titleLarge)
                    Text(
                        t("حسابداری هوشمند و آفلاین", "Smart Offline Accounting"),
                        style = MaterialTheme.typography.labelSmall,
                        color = sem.textMuted,
                    )
                }
            }
            TextButton(onClick = onToggleLang) {
                Text(if (isPersian) "English" else "فارسی")
            }
        }

        Surface(
            shape = RoundedCornerShape(24.dp),
            color = Color.Transparent,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Box(
                modifier = Modifier
                    .background(Brush.linearGradient(listOf(sem.heroStart, sem.heroMid, sem.heroEnd)))
                    .padding(22.dp),
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        text = t("مدیریت حرفه‌ای کسب‌وکار بدون وابستگی به اینترنت", "Run your business anywhere — online or offline"),
                        style = MaterialTheme.typography.headlineSmall,
                        color = Color.White,
                    )
                    Text(
                        text = t(
                            "فاکتور، انبار، چک صیادی، دستیار پیامک بانکی و گزارش‌های مالی شما با رمزنگاری کامل روی همین دستگاه ذخیره می‌شوند.",
                            "Invoices, inventory, Sayad checks, bank SMS parsing, and reports stay encrypted right on your device.",
                        ),
                        style = MaterialTheme.typography.bodySmall,
                        color = Color(0xFFCBD5E1),
                    )
                    Spacer(Modifier.height(4.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        FeatureBadge(Icons.Rounded.Shield, t("رمزنگاری بانکی", "AES-256"))
                        FeatureBadge(Icons.Rounded.CloudOff, t("آفلاین واقعی", "Offline First"))
                    }
                }
            }
        }

        Surface(
            shape = RoundedCornerShape(22.dp),
            color = MaterialTheme.colorScheme.surface,
            border = BorderStroke(1.dp, sem.cardBorder),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(
                modifier = Modifier.padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(
                    text = t("ورود به فضای کاری", "Open Workspace"),
                    style = MaterialTheme.typography.titleMedium,
                )

                if (slots.isNotEmpty()) {
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(slots) { s ->
                            FilterChip(
                                selected = slot == s,
                                onClick = { slot = s },
                                leadingIcon = {
                                    Icon(Icons.Rounded.Business, contentDescription = null, modifier = Modifier.size(16.dp))
                                },
                                label = { Text(s) },
                            )
                        }
                    }
                }

                OutlinedTextField(
                    value = slot,
                    onValueChange = { slot = it },
                    label = { Text(t("نام فضای کاری / کسب‌وکار", "Business workspace name")) },
                    leadingIcon = { Icon(Icons.Rounded.Business, contentDescription = null) },
                    singleLine = true,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = passphrase,
                    onValueChange = {
                        passphrase = it
                        errorMsg = null
                    },
                    label = { Text(t("رمز عبور خزانه (حداقل ۶ کاراکتر)", "Vault password (6+ chars)")) },
                    leadingIcon = { Icon(Icons.Rounded.Lock, contentDescription = null) },
                    trailingIcon = {
                        IconButton(onClick = { showPassword = !showPassword }) {
                            Icon(
                                if (showPassword) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                contentDescription = t("نمایش رمز", "Toggle password"),
                            )
                        }
                    },
                    visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                    isError = errorMsg != null,
                    supportingText = errorMsg?.let { { Text(it) } },
                    singleLine = true,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth(),
                )

                Button(
                    onClick = {
                        if (passphrase.length < 6) {
                            errorMsg = t("رمز عبور باید حداقل ۶ کاراکتر باشد.", "Password must be at least 6 characters.")
                            return@Button
                        }
                        loading = true
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                HesabixNativeBridge.openVault(vaultBaseDir, passphrase, slot)
                            }
                            loading = false
                            when (res) {
                                is BridgeResult.Ok -> {
                                    onMessage(t("فضای کاری با موفقیت باز شد.", "Workspace unlocked."))
                                    onVaultOpened(res.data, slot)
                                }
                                is BridgeResult.Err -> errorMsg = res.message
                            }
                        }
                    },
                    enabled = !loading,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(52.dp),
                ) {
                    Text(
                        text = if (loading) t("در حال بازگشایی امن…", "Unlocking securely…") else t("ورود / ساخت کسب‌وکار", "Open / Create Workspace"),
                        fontWeight = FontWeight.SemiBold,
                    )
                }

                Text(
                    text = t(
                        "رمز خزانه روی دستگاه ذخیره نمی‌شود؛ لطفاً آن را در جای امن نگه دارید.",
                        "Your vault password is never stored on disk; keep it in a safe place.",
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = sem.textMuted,
                )
            }
        }

        Surface(
            shape = RoundedCornerShape(22.dp),
            color = MaterialTheme.colorScheme.surface,
            border = BorderStroke(1.dp, sem.cardBorder),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(
                modifier = Modifier.padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(Icons.Rounded.Dns, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                    Text(t("سرور اختصاصی (اختیاری)", "Custom Server URL (Optional)"), style = MaterialTheme.typography.titleSmall)
                }
                OutlinedTextField(
                    value = serverUrl,
                    onValueChange = onServerUrlChange,
                    label = { Text(t("آدرس سرور (https://...)", "Server URL (https://...)")) },
                    placeholder = { Text("https://erp.company.ir") },
                    leadingIcon = { Icon(Icons.Rounded.Dns, contentDescription = null) },
                    singleLine = true,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedButton(
                    onClick = {
                        if (serverUrl.isBlank()) return@OutlinedButton
                        fetchingBrand = true
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                HesabixNativeBridge.fetchRemoteBranding(serverUrl.trim())
                            }
                            fetchingBrand = false
                            when (res) {
                                is BridgeResult.Ok -> {
                                    onBrandingFetched(
                                        res.data.serverUrl,
                                        res.data.brandName,
                                        res.data.logoMime,
                                        res.data.logoBase64,
                                    )
                                    onMessage(
                                        t(
                                            "برند «${res.data.brandName}» از سرور بارگذاری شد.",
                                            "Loaded brand '${res.data.brandName}' from server.",
                                        ),
                                    )
                                }
                                is BridgeResult.Err -> onMessage(res.message)
                            }
                        }
                    },
                    enabled = !fetchingBrand && serverUrl.isNotBlank(),
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        if (fetchingBrand) {
                            t("در حال اتصال و دریافت برند…", "Connecting & loading brand…")
                        } else {
                            t("ذخیره و دریافت برند", "Connect & Load Brand")
                        },
                    )
                }
                Text(
                    text = t(
                        "آدرس سرورهای خودمیزبان HTTPS (و localhost/شبکه داخلی) پشتیبانی می‌شود و نام و لوگوی سرور به‌صورت خودکار دریافت می‌شود.",
                        "Supports self-hosted HTTPS servers (plus localhost/LAN HTTP) and fetches brand name & logo automatically.",
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = sem.textMuted,
                )
            }
        }
    }
}

@Composable
private fun FeatureBadge(icon: ImageVector, label: String) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(50))
            .background(Color.White.copy(alpha = 0.14f))
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Icon(icon, contentDescription = null, tint = Color(0xFF99F6E4), modifier = Modifier.size(14.dp))
        Text(label, style = MaterialTheme.typography.labelSmall, color = Color.White)
    }
}
