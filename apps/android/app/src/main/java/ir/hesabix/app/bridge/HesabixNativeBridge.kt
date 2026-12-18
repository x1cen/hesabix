package ir.hesabix.app.bridge

import org.json.JSONArray
import org.json.JSONObject

sealed interface BridgeResult<out T> {
    data class Ok<T>(val data: T) : BridgeResult<T>
    data class Err(val message: String) : BridgeResult<Nothing>
}

data class PersonItem(
    val id: String,
    val code: String,
    val aliasName: String,
    val syncState: String,
)

data class ProductItem(
    val id: String,
    val code: String,
    val name: String,
    val salePrice: String,
    val syncState: String,
)

data class DocumentItem(
    val id: String,
    val code: String?,
    val provisionalCode: String?,
    val documentDate: String,
    val documentType: String,
    val description: String?,
    val syncState: String,
    val totalDisplay: String,
)

data class ConflictItem(
    val id: String,
    val entityType: String,
    val entityId: String,
    val reason: String,
    val message: String,
)

data class DashboardSnapshot(
    val personsCount: Long,
    val productsCount: Long,
    val documentsCount: Long,
    val pendingOps: Long,
    val openConflicts: Long,
    val jalaliToday: String,
    val pinSet: Boolean,
    val pinLocked: Boolean,
    val persons: List<PersonItem>,
    val products: List<ProductItem>,
    val recentDocuments: List<DocumentItem>,
    val conflicts: List<ConflictItem>,
)

data class InvoiceCreated(
    val id: String,
    val provisionalCode: String,
    val totalDisplay: String,
    val receipt: String,
)

data class SyncSummary(
    val pushedOk: Long,
    val conflicted: Long,
    val pulled: Long,
    val lastServerSeq: Long,
)

data class LogoutCheckResult(
    val safe: Boolean,
    val pendingOps: Long,
)

object HesabixNativeBridge {
    init {
        System.loadLibrary("hesabix_android_ffi")
    }

    private external fun nativeVersion(): String
    private external fun nativeOpenVault(dataDir: String, passphrase: String, businessSlot: String): String
    private external fun nativeDashboard(): String
    private external fun nativeCreatePerson(code: String, name: String, phone: String): String
    private external fun nativeSearchPersons(query: String): String
    private external fun nativeCreateProduct(code: String, name: String, unitPrice: String): String
    private external fun nativeSearchProducts(query: String): String
    private external fun nativeCreateInvoice(
        personId: String,
        description: String,
        amount: String,
        taxPercent: String,
        faLocale: Boolean,
    ): String
    private external fun nativeValidateJournal(debit: String, credit: String): String
    private external fun nativeExportCsv(): String
    private external fun nativeTriggerSync(serverUrl: String, accessToken: String): String
    private external fun nativeResolveConflict(conflictId: String, strategy: String): String
    private external fun nativeSetPin(pin: String): String
    private external fun nativeVerifyPin(pin: String): String
    private external fun nativeCheckLogout(): String
    private external fun nativeWipeVault(): String

    private inline fun <T> parseObject(raw: String, map: (JSONObject) -> T): BridgeResult<T> =
        try {
            val root = JSONObject(raw)
            if (root.optBoolean("ok", false)) {
                BridgeResult.Ok(map(root.getJSONObject("data")))
            } else {
                BridgeResult.Err(root.optString("error", "Unknown native error"))
            }
        } catch (e: Exception) {
            BridgeResult.Err(e.message ?: "JSON parse error")
        }

    private inline fun <T> parseArray(raw: String, map: (JSONArray) -> T): BridgeResult<T> =
        try {
            val root = JSONObject(raw)
            if (root.optBoolean("ok", false)) {
                BridgeResult.Ok(map(root.getJSONArray("data")))
            } else {
                BridgeResult.Err(root.optString("error", "Unknown native error"))
            }
        } catch (e: Exception) {
            BridgeResult.Err(e.message ?: "JSON parse error")
        }

    fun version(): BridgeResult<Pair<String, String>> = parseObject(nativeVersion()) {
        it.optString("version") to it.optString("jalali_today")
    }

    fun openVault(dataDir: String, passphrase: String, businessSlot: String): BridgeResult<DashboardSnapshot> =
        parseObject(nativeOpenVault(dataDir, passphrase, businessSlot), ::decodeDashboard)

    fun dashboard(): BridgeResult<DashboardSnapshot> =
        parseObject(nativeDashboard(), ::decodeDashboard)

    fun createPerson(code: String, name: String, phone: String): BridgeResult<String> =
        parseObject(nativeCreatePerson(code, name, phone)) { it.optString("op_id") }

    fun searchPersons(query: String): BridgeResult<List<PersonItem>> =
        parseArray(nativeSearchPersons(query), ::decodePersons)

    fun createProduct(code: String, name: String, unitPrice: String): BridgeResult<String> =
        parseObject(nativeCreateProduct(code, name, unitPrice)) { it.optString("id") }

    fun searchProducts(query: String): BridgeResult<List<ProductItem>> =
        parseArray(nativeSearchProducts(query), ::decodeProducts)

    fun createInvoice(
        personId: String,
        description: String,
        amount: String,
        taxPercent: String,
        faLocale: Boolean,
    ): BridgeResult<InvoiceCreated> =
        parseObject(nativeCreateInvoice(personId, description, amount, taxPercent, faLocale)) {
            InvoiceCreated(
                id = it.optString("id"),
                provisionalCode = it.optString("provisional_code"),
                totalDisplay = it.optString("total_display"),
                receipt = it.optString("receipt"),
            )
        }

    fun validateJournal(debit: String, credit: String): BridgeResult<Pair<String, String>> =
        parseObject(nativeValidateJournal(debit, credit)) {
            it.optString("debit") to it.optString("credit")
        }

    fun exportCsv(): BridgeResult<Pair<String, String>> =
        parseObject(nativeExportCsv()) {
            it.optString("filename") to it.optString("csv")
        }

    fun triggerSync(serverUrl: String, accessToken: String): BridgeResult<SyncSummary> =
        parseObject(nativeTriggerSync(serverUrl, accessToken)) {
            SyncSummary(
                pushedOk = it.optLong("pushed_ok"),
                conflicted = it.optLong("conflicted"),
                pulled = it.optLong("pulled"),
                lastServerSeq = it.optLong("last_server_seq"),
            )
        }

    fun resolveConflict(conflictId: String, strategy: String): BridgeResult<String> =
        parseObject(nativeResolveConflict(conflictId, strategy)) {
            it.optString("exported_bundle", "resolved")
        }

    fun setPin(pin: String): BridgeResult<Boolean> =
        parseObject(nativeSetPin(pin)) { it.optBoolean("pin_locked", true) }

    fun verifyPin(pin: String): BridgeResult<Boolean> =
        parseObject(nativeVerifyPin(pin)) { it.optBoolean("verified", false) }

    fun checkLogout(): BridgeResult<LogoutCheckResult> =
        parseObject(nativeCheckLogout()) {
            LogoutCheckResult(
                safe = it.optBoolean("safe", false),
                pendingOps = it.optLong("pending_ops", 0L),
            )
        }

    fun wipeVault(): BridgeResult<Boolean> =
        parseObject(nativeWipeVault()) { it.optBoolean("wiped", false) }

    private fun decodeDashboard(o: JSONObject): DashboardSnapshot = DashboardSnapshot(
        personsCount = o.optLong("persons_count"),
        productsCount = o.optLong("products_count"),
        documentsCount = o.optLong("documents_count"),
        pendingOps = o.optLong("pending_ops"),
        openConflicts = o.optLong("open_conflicts"),
        jalaliToday = o.optString("jalali_today"),
        pinSet = o.optBoolean("pin_set"),
        pinLocked = o.optBoolean("pin_locked"),
        persons = decodePersons(o.optJSONArray("persons") ?: JSONArray()),
        products = decodeProducts(o.optJSONArray("products") ?: JSONArray()),
        recentDocuments = decodeDocuments(o.optJSONArray("recent_documents") ?: JSONArray()),
        conflicts = decodeConflicts(o.optJSONArray("conflicts") ?: JSONArray()),
    )

    private fun decodePersons(arr: JSONArray): List<PersonItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                PersonItem(
                    id = o.optString("id"),
                    code = o.optString("code"),
                    aliasName = o.optString("alias_name"),
                    syncState = o.optString("sync_state"),
                ),
            )
        }
    }

    private fun decodeProducts(arr: JSONArray): List<ProductItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                ProductItem(
                    id = o.optString("id"),
                    code = o.optString("code"),
                    name = o.optString("name"),
                    salePrice = o.optString("sale_price"),
                    syncState = o.optString("sync_state"),
                ),
            )
        }
    }

    private fun decodeDocuments(arr: JSONArray): List<DocumentItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                DocumentItem(
                    id = o.optString("id"),
                    code = if (o.isNull("code")) null else o.optString("code"),
                    provisionalCode = if (o.isNull("provisional_code")) null else o.optString("provisional_code"),
                    documentDate = o.optString("document_date"),
                    documentType = o.optString("document_type"),
                    description = if (o.isNull("description")) null else o.optString("description"),
                    syncState = o.optString("sync_state"),
                    totalDisplay = o.optString("total_display"),
                ),
            )
        }
    }

    private fun decodeConflicts(arr: JSONArray): List<ConflictItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                ConflictItem(
                    id = o.optString("id"),
                    entityType = o.optString("entity_type"),
                    entityId = o.optString("entity_id"),
                    reason = o.optString("reason"),
                    message = o.optString("message"),
                ),
            )
        }
    }
}
