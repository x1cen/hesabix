package ir.hesabix.app.bridge

sealed interface BridgeResult<out T> {
    data class Ok<T>(val data: T) : BridgeResult<T>
    data class Err(val message: String) : BridgeResult<Nothing>
}

data class FinancialKpis(
    val totalLiquidity: String,
    val bankTotal: String,
    val cashTotal: String,
    val pettyTotal: String,
    val todaySales: String,
    val todayExpenses: String,
    val totalSales: String,
    val totalExpenses: String,
    val netProfit: String,
    val receivables: String,
    val payables: String,
    val checksDueSoon: Long,
    val checksOverdue: Long,
    val lowStockCount: Long,
)

data class ChartDayPoint(
    val isoDate: String,
    val label: String,
    val sales: String,
    val expenses: String,
)

data class AccountItem(
    val id: String,
    val code: String,
    val name: String,
    val accountType: String,
    val syncState: String,
)

data class PersonItem(
    val id: String,
    val code: String,
    val aliasName: String,
    val syncState: String,
    val roles: List<String> = listOf("customer"),
    val phone: String? = null,
    val nationalId: String? = null,
    val address: String? = null,
    val balance: String = "0",
)

data class ProductItem(
    val id: String,
    val code: String,
    val name: String,
    val salePrice: String,
    val syncState: String,
    val itemType: String = "product",
    val purchasePrice: String = "0",
    val barcode: String? = null,
    val unit: String = "عدد",
    val categoryName: String? = null,
    val stockQty: String = "0",
    val minStock: String = "0",
)

data class WarehouseItem(
    val id: String,
    val code: String,
    val name: String,
)

data class WarehouseDocItem(
    val id: String,
    val provisionalCode: String?,
    val docType: String,
    val documentDate: String,
    val jalaliDate: String,
    val productId: String,
    val productName: String,
    val quantity: String,
    val unitCost: String,
    val notes: String?,
)

data class BankAccountItem(
    val id: String,
    val code: String,
    val name: String,
    val bankName: String?,
    val cardNumber: String?,
    val shebaNumber: String?,
    val balance: String,
)

data class CashVaultItem(
    val id: String,
    val code: String,
    val name: String,
    val holderName: String?,
    val balance: String,
)

data class TreasuryEntryItem(
    val id: String,
    val provisionalCode: String?,
    val entryKind: String,
    val entryDate: String,
    val jalaliDate: String,
    val amount: String,
    val personName: String?,
    val sourceName: String?,
    val targetName: String?,
    val category: String?,
    val description: String?,
)

data class CheckItem(
    val id: String,
    val direction: String,
    val checkNumber: String,
    val sayadCode: String?,
    val bankName: String?,
    val personName: String?,
    val bankAccountId: String?,
    val bankAccountName: String?,
    val issueDate: String,
    val dueDate: String,
    val jalaliDueDate: String,
    val daysUntilDue: Long,
    val amount: String,
    val status: String,
    val notes: String?,
)

data class DocumentItem(
    val id: String,
    val code: String?,
    val provisionalCode: String?,
    val documentDate: String,
    val jalaliDate: String,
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

data class FullDashboard(
    val businessSlot: String,
    val businessName: String,
    val brandName: String = "",
    val brandLogoMime: String? = null,
    val brandLogoBase64: String? = null,
    val customServerUrl: String = "",
    val serverLoggedIn: Boolean = false,
    val serverUserEmail: String? = null,
    val currencyUnit: String,
    val defaultVat: String,
    val lastSyncAt: String?,
    val personsCount: Long,
    val productsCount: Long,
    val documentsCount: Long,
    val pendingOps: Long,
    val openConflicts: Long,
    val jalaliToday: String,
    val isoToday: String,
    val pinSet: Boolean,
    val pinLocked: Boolean,
    val kpis: FinancialKpis,
    val chart7d: List<ChartDayPoint>,
    val accounts: List<AccountItem>,
    val persons: List<PersonItem>,
    val products: List<ProductItem>,
    val warehouses: List<WarehouseItem>,
    val warehouseDocs: List<WarehouseDocItem>,
    val banks: List<BankAccountItem>,
    val cashRegisters: List<CashVaultItem>,
    val pettyCash: List<CashVaultItem>,
    val treasuryEntries: List<TreasuryEntryItem>,
    val checks: List<CheckItem>,
    val recentDocuments: List<DocumentItem>,
    val conflicts: List<ConflictItem>,
)

data class InvoiceCartLine(
    val key: String,
    val productId: String?,
    val productName: String,
    val quantity: String,
    val unitPrice: String,
    val discount: String = "0",
)

data class InvoiceCreatedFull(
    val id: String,
    val provisionalCode: String,
    val subtotal: String,
    val discountTotal: String,
    val taxTotal: String,
    val totalDisplay: String,
    val receipt: String,
)

data class ParsedBankSms(
    val direction: String,
    val suggestedKind: String,
    val amountRial: String,
    val bankName: String?,
    val accountTail: String?,
    val summary: String,
)

data class JalaliDateInfo(
    val isoDate: String,
    val year: Int,
    val month: Int,
    val day: Int,
    val formatted: String,
    val monthNameFa: String,
    val monthDays: Int,
)

data class TrialBalanceRow(
    val accountCode: String,
    val accountName: String,
    val accountType: String,
    val debit: String,
    val credit: String,
    val net: String,
)

data class PartyBalanceRow(
    val id: String,
    val name: String,
    val phone: String?,
    val amount: String,
)

data class FinancialReportsSnapshot(
    val trialBalance: List<TrialBalanceRow>,
    val revenue: String,
    val expenses: String,
    val netProfit: String,
    val assets: String,
    val liabilities: String,
    val equity: String,
    val debtors: List<PartyBalanceRow>,
    val creditors: List<PartyBalanceRow>,
    val inventoryValue: String,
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

data class RemoteBrandingResult(
    val brandName: String,
    val logoMime: String?,
    val logoBase64: String?,
    val serverUrl: String,
)

data class SyncClientStatusItem(
    val deviceId: String,
    val clientName: String?,
    val platform: String?,
    val lastSyncAt: String,
    val lastPushAt: String?,
    val lastPullAt: String?,
    val lastServerSeq: Long,
    val lagEvents: Long,
)

data class ServerSyncClientsResult(
    val currentDeviceId: String,
    val myStatus: SyncClientStatusItem?,
    val clients: List<SyncClientStatusItem>,
)
