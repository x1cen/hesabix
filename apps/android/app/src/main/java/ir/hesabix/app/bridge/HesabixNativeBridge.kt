package ir.hesabix.app.bridge

import org.json.JSONArray
import org.json.JSONObject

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
    private external fun nativeInvoke(command: String, payloadJson: String): String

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

    private fun invoke(command: String, payload: JSONObject = JSONObject()): String =
        nativeInvoke(command, payload.toString())

    fun version(): BridgeResult<Pair<String, String>> = parseObject(nativeVersion()) {
        it.optString("version") to it.optString("jalali_today")
    }

    fun openVault(dataDir: String, passphrase: String, businessSlot: String): BridgeResult<FullDashboard> {
        val openRes = parseObject(nativeOpenVault(dataDir, passphrase, businessSlot)) { it }
        return when (openRes) {
            is BridgeResult.Ok -> dashboardFull()
            is BridgeResult.Err -> openRes
        }
    }

    fun dashboardFull(): BridgeResult<FullDashboard> =
        parseObject(invoke("dashboard_full"), ::decodeFullDashboard)

    fun listBusinessSlots(dataDir: String): BridgeResult<List<String>> =
        parseArray(invoke("list_business_slots", JSONObject().put("data_dir", dataDir))) { arr ->
            buildList {
                for (i in 0 until arr.length()) add(arr.optString(i))
            }
        }

    fun createAccount(code: String, name: String, accountType: String): BridgeResult<String> =
        parseObject(
            invoke(
                "create_account",
                JSONObject()
                    .put("code", code)
                    .put("name", name)
                    .put("account_type", accountType),
            ),
        ) { it.optString("id") }

    fun createPersonFull(
        aliasName: String,
        roles: List<String>,
        phone: String,
        nationalId: String,
        address: String,
        openingBalance: String,
        code: String = "",
    ): BridgeResult<String> = parseObject(
        invoke(
            "create_person_full",
            JSONObject()
                .put("code", code)
                .put("alias_name", aliasName)
                .put("roles", JSONArray(roles))
                .put("phone", phone)
                .put("national_id", nationalId)
                .put("address", address)
                .put("opening_balance", openingBalance.ifBlank { "0" }),
        ),
    ) { it.optString("id") }

    fun searchPersonsFull(query: String): BridgeResult<List<PersonItem>> =
        parseArray(invoke("search_persons", JSONObject().put("query", query)), ::decodePersons)

    fun createProductFull(
        name: String,
        itemType: String,
        salePrice: String,
        purchasePrice: String,
        barcode: String,
        unit: String,
        categoryName: String,
        initialStock: String,
        minStock: String,
        code: String = "",
    ): BridgeResult<String> = parseObject(
        invoke(
            "create_product_full",
            JSONObject()
                .put("code", code)
                .put("name", name)
                .put("item_type", itemType)
                .put("sale_price", salePrice.ifBlank { "0" })
                .put("purchase_price", purchasePrice.ifBlank { "0" })
                .put("barcode", barcode)
                .put("unit", unit.ifBlank { "عدد" })
                .put("category_name", categoryName)
                .put("initial_stock", initialStock.ifBlank { "0" })
                .put("min_stock", minStock.ifBlank { "0" }),
        ),
    ) { it.optString("id") }

    fun searchProductsFull(query: String): BridgeResult<List<ProductItem>> =
        parseArray(invoke("search_products", JSONObject().put("query", query)), ::decodeProducts)

    fun createWarehouse(name: String): BridgeResult<String> =
        parseObject(invoke("create_warehouse", JSONObject().put("name", name))) { it.optString("id") }

    fun createWarehouseDoc(
        docType: String,
        productId: String,
        quantity: String,
        unitCost: String,
        documentDate: String,
        notes: String,
    ): BridgeResult<String> = parseObject(
        invoke(
            "create_warehouse_doc",
            JSONObject()
                .put("doc_type", docType)
                .put("product_id", productId)
                .put("quantity", quantity)
                .put("unit_cost", unitCost.ifBlank { "0" })
                .put("document_date", documentDate)
                .put("notes", notes),
        ),
    ) { it.optString("provisional_code") }

    fun createBankAccount(
        name: String,
        bankName: String,
        cardNumber: String,
        shebaNumber: String,
        openingBalance: String,
    ): BridgeResult<String> = parseObject(
        invoke(
            "create_bank_account",
            JSONObject()
                .put("name", name)
                .put("bank_name", bankName)
                .put("card_number", cardNumber)
                .put("sheba_number", shebaNumber)
                .put("opening_balance", openingBalance.ifBlank { "0" }),
        ),
    ) { it.optString("id") }

    fun createCashRegister(name: String, openingBalance: String): BridgeResult<String> = parseObject(
        invoke(
            "create_cash_register",
            JSONObject()
                .put("name", name)
                .put("opening_balance", openingBalance.ifBlank { "0" }),
        ),
    ) { it.optString("id") }

    fun createPettyCash(name: String, holderName: String, openingBalance: String): BridgeResult<String> =
        parseObject(
            invoke(
                "create_petty_cash",
                JSONObject()
                    .put("name", name)
                    .put("holder_name", holderName)
                    .put("opening_balance", openingBalance.ifBlank { "0" }),
            ),
        ) { it.optString("id") }

    fun createTreasuryEntry(
        entryKind: String,
        amount: String,
        entryDate: String,
        personId: String?,
        sourceKind: String?,
        sourceId: String?,
        targetKind: String?,
        targetId: String?,
        category: String,
        referenceNo: String,
        description: String,
    ): BridgeResult<String> = parseObject(
        invoke(
            "create_treasury_entry",
            JSONObject()
                .put("entry_kind", entryKind)
                .put("amount", amount)
                .put("entry_date", entryDate)
                .put("person_id", personId ?: "")
                .put("source_kind", sourceKind ?: "cash")
                .put("source_id", sourceId ?: "")
                .put("target_kind", targetKind ?: "cash")
                .put("target_id", targetId ?: "")
                .put("category", category)
                .put("reference_no", referenceNo)
                .put("description", description),
        ),
    ) { it.optString("provisional_code") }

    fun createCheck(
        direction: String,
        checkNumber: String,
        sayadCode: String,
        bankName: String,
        personId: String?,
        bankAccountId: String?,
        dueDate: String,
        amount: String,
        notes: String,
    ): BridgeResult<String> = parseObject(
        invoke(
            "create_check",
            JSONObject()
                .put("direction", direction)
                .put("check_number", checkNumber)
                .put("sayad_code", sayadCode)
                .put("bank_name", bankName)
                .put("person_id", personId ?: "")
                .put("bank_account_id", bankAccountId ?: "")
                .put("due_date", dueDate)
                .put("amount", amount)
                .put("notes", notes),
        ),
    ) { it.optString("id") }

    fun updateCheckStatus(checkId: String, status: String, bankAccountId: String? = null): BridgeResult<Boolean> =
        parseObject(
            invoke(
                "update_check_status",
                JSONObject()
                    .put("check_id", checkId)
                    .put("status", status)
                    .put("bank_account_id", bankAccountId ?: ""),
            ),
        ) { it.optBoolean("updated", false) }

    fun parseBankSms(text: String): BridgeResult<ParsedBankSms> =
        parseObject(invoke("parse_bank_sms", JSONObject().put("text", text))) {
            ParsedBankSms(
                direction = it.optString("direction", "inflow"),
                suggestedKind = it.optString("suggested_kind", "receipt"),
                amountRial = it.optString("amount_rial", "0"),
                bankName = it.optNullableString("bank_name"),
                accountTail = it.optNullableString("account_tail"),
                summary = it.optString("summary"),
            )
        }

    fun createInvoiceFull(
        kind: String,
        personId: String?,
        documentDate: String,
        lines: List<InvoiceCartLine>,
        invoiceDiscount: String,
        taxPercent: String,
        paymentMethod: String,
        vaultKind: String?,
        vaultId: String?,
        description: String,
        faLocale: Boolean,
    ): BridgeResult<InvoiceCreatedFull> {
        val arr = JSONArray()
        for (l in lines) {
            arr.put(
                JSONObject()
                    .put("product_id", l.productId ?: "")
                    .put("product_name", l.productName)
                    .put("quantity", l.quantity)
                    .put("unit_price", l.unitPrice)
                    .put("discount", l.discount.ifBlank { "0" }),
            )
        }
        return parseObject(
            invoke(
                "create_invoice_full",
                JSONObject()
                    .put("kind", kind)
                    .put("person_id", personId ?: "")
                    .put("document_date", documentDate)
                    .put("lines", arr)
                    .put("invoice_discount", invoiceDiscount.ifBlank { "0" })
                    .put("tax_percent", taxPercent.ifBlank { "0" })
                    .put("payment_method", paymentMethod)
                    .put("vault_kind", vaultKind ?: "cash")
                    .put("vault_id", vaultId ?: "")
                    .put("description", description)
                    .put("fa_locale", faLocale),
            ),
        ) {
            InvoiceCreatedFull(
                id = it.optString("id"),
                provisionalCode = it.optString("provisional_code"),
                subtotal = it.optString("subtotal"),
                discountTotal = it.optString("discount_total"),
                taxTotal = it.optString("tax_total"),
                totalDisplay = it.optString("total_display"),
                receipt = it.optString("receipt"),
            )
        }
    }

    fun postJournalVoucher(
        documentDate: String,
        description: String,
        lines: List<Triple<String, String, String>>,
    ): BridgeResult<String> {
        val arr = JSONArray()
        for ((acct, dr, cr) in lines) {
            arr.put(
                JSONObject()
                    .put("account_code", acct)
                    .put("debit", dr.ifBlank { "0" })
                    .put("credit", cr.ifBlank { "0" }),
            )
        }
        return parseObject(
            invoke(
                "post_journal_voucher",
                JSONObject()
                    .put("document_date", documentDate)
                    .put("description", description)
                    .put("lines", arr),
            ),
        ) { it.optString("provisional_code") }
    }

    fun financialReports(): BridgeResult<FinancialReportsSnapshot> =
        parseObject(invoke("financial_reports")) { o ->
            val pnl = o.optJSONObject("pnl") ?: JSONObject()
            val bs = o.optJSONObject("balance_sheet") ?: JSONObject()
            FinancialReportsSnapshot(
                trialBalance = decodeTrialBalance(o.optJSONArray("trial_balance") ?: JSONArray()),
                revenue = pnl.optString("revenue", "0"),
                expenses = pnl.optString("expenses", "0"),
                netProfit = pnl.optString("net_profit", "0"),
                assets = bs.optString("assets", "0"),
                liabilities = bs.optString("liabilities", "0"),
                equity = bs.optString("equity", "0"),
                debtors = decodePartyBalances(o.optJSONArray("debtors") ?: JSONArray()),
                creditors = decodePartyBalances(o.optJSONArray("creditors") ?: JSONArray()),
                inventoryValue = o.optString("inventory_value", "0"),
            )
        }

    fun convertJalali(
        isoDate: String? = null,
        year: Int? = null,
        month: Int? = null,
        day: Int? = null,
    ): BridgeResult<JalaliDateInfo> {
        val payload = JSONObject()
        if (!isoDate.isNullOrBlank()) payload.put("iso_date", isoDate)
        if (year != null && month != null && day != null) {
            payload.put("year", year).put("month", month).put("day", day)
        }
        return parseObject(invoke("jalali_convert", payload)) {
            JalaliDateInfo(
                isoDate = it.optString("iso_date"),
                year = it.optInt("year"),
                month = it.optInt("month"),
                day = it.optInt("day"),
                formatted = it.optString("formatted"),
                monthNameFa = it.optString("month_name_fa"),
                monthDays = it.optInt("month_days", 30),
            )
        }
    }

    fun updateSettings(
        businessName: String? = null,
        currencyUnit: String? = null,
        defaultVat: String? = null,
    ): BridgeResult<Boolean> {
        val payload = JSONObject()
        if (!businessName.isNullOrBlank()) payload.put("business_name", businessName)
        if (!currencyUnit.isNullOrBlank()) payload.put("currency_unit", currencyUnit)
        if (!defaultVat.isNullOrBlank()) payload.put("default_vat", defaultVat)
        return parseObject(invoke("update_settings", payload)) { it.optBoolean("updated", false) }
    }

    fun updateBranding(
        brandName: String? = null,
        logoMime: String? = null,
        logoBase64: String? = null,
        clearLogo: Boolean = false,
        customServerUrl: String? = null,
    ): BridgeResult<Boolean> {
        val payload = JSONObject()
        if (!brandName.isNullOrBlank()) payload.put("brand_name", brandName)
        if (clearLogo) {
            payload.put("clear_brand_logo", true)
        } else if (!logoBase64.isNullOrBlank()) {
            payload.put("brand_logo_base64", logoBase64)
            if (!logoMime.isNullOrBlank()) payload.put("brand_logo_mime", logoMime)
        }
        if (customServerUrl != null) payload.put("custom_server_url", customServerUrl)
        return parseObject(invoke("update_settings", payload)) { it.optBoolean("updated", false) }
    }

    fun fetchRemoteBranding(
        serverUrl: String,
        accessToken: String? = null,
    ): BridgeResult<RemoteBrandingResult> {
        val payload = JSONObject().put("server_url", serverUrl)
        if (!accessToken.isNullOrBlank()) payload.put("access_token", accessToken)
        return parseObject(invoke("fetch_remote_branding", payload)) {
            RemoteBrandingResult(
                brandName = it.optString("brand_name", "Hesabix"),
                logoMime = it.optNullableString("logo_mime"),
                logoBase64 = it.optNullableString("logo_base64"),
                serverUrl = it.optString("normalized_server_url", serverUrl.trim().trimEnd('/')),
            )
        }
    }

    fun pushRemoteBranding(
        serverUrl: String,
        accessToken: String = "",
        brandName: String,
        logoMime: String? = null,
        logoBase64: String? = null,
        clearLogo: Boolean = false,
        instanceWide: Boolean = false,
    ): BridgeResult<RemoteBrandingResult> {
        val payload = JSONObject()
            .put("server_url", serverUrl)
            .put("access_token", accessToken)
            .put("brand_name", brandName)
            .put("clear_logo", clearLogo)
            .put("instance_wide", instanceWide)
        if (!clearLogo && !logoBase64.isNullOrBlank()) {
            payload.put("logo_base64", logoBase64)
            if (!logoMime.isNullOrBlank()) payload.put("logo_mime", logoMime)
        }
        return parseObject(invoke("push_remote_branding", payload)) {
            RemoteBrandingResult(
                brandName = it.optString("brand_name", brandName),
                logoMime = it.optNullableString("logo_mime"),
                logoBase64 = it.optNullableString("logo_base64"),
                serverUrl = serverUrl.trim().trimEnd('/'),
            )
        }
    }

    fun lockNow(): BridgeResult<Boolean> =
        parseObject(invoke("lock_now")) { it.optBoolean("pin_locked", false) }

    fun unlockBiometric(): BridgeResult<Boolean> =
        parseObject(invoke("unlock_biometric")) { !it.optBoolean("pin_locked", true) }

    fun clearPin(): BridgeResult<Boolean> =
        parseObject(invoke("clear_pin")) { !it.optBoolean("pin_set", true) }

    fun exportCsv(): BridgeResult<Pair<String, String>> =
        parseObject(invoke("export_csv")) {
            it.optString("filename") to it.optString("csv")
        }

    fun triggerSync(serverUrl: String, accessToken: String = ""): BridgeResult<SyncSummary> =
        parseObject(nativeTriggerSync(serverUrl, accessToken)) {
            SyncSummary(
                pushedOk = it.optLong("pushed_ok"),
                conflicted = it.optLong("conflicted"),
                pulled = it.optLong("pulled"),
                lastServerSeq = it.optLong("last_server_seq"),
            )
        }

    fun serverLogin(serverUrl: String, identifier: String, password: String): BridgeResult<String> =
        parseObject(
            invoke(
                "server_login",
                JSONObject()
                    .put("server_url", serverUrl)
                    .put("identifier", identifier)
                    .put("password", password),
            ),
        ) { it.optString("email", identifier) }

    fun serverLogout(serverUrl: String = ""): BridgeResult<Boolean> =
        parseObject(invoke("server_logout", JSONObject().put("server_url", serverUrl))) {
            it.optBoolean("logged_out", true)
        }

    private fun decodeSyncClientStatus(o: JSONObject): SyncClientStatusItem =
        SyncClientStatusItem(
            deviceId = o.optString("device_id"),
            clientName = o.optNullableString("client_name"),
            platform = o.optNullableString("platform"),
            lastSyncAt = o.optString("last_sync_at"),
            lastPushAt = o.optNullableString("last_push_at"),
            lastPullAt = o.optNullableString("last_pull_at"),
            lastServerSeq = o.optLong("last_server_seq"),
            lagEvents = o.optLong("lag_events"),
        )

    fun fetchSyncClients(serverUrl: String, accessToken: String = ""): BridgeResult<ServerSyncClientsResult> =
        parseObject(
            invoke(
                "fetch_sync_clients",
                JSONObject()
                    .put("server_url", serverUrl)
                    .put("access_token", accessToken),
            ),
        ) { o ->
            val myObj = o.optJSONObject("my_status")
            val arr = o.optJSONArray("clients") ?: JSONArray()
            val list = buildList {
                for (i in 0 until arr.length()) {
                    add(decodeSyncClientStatus(arr.getJSONObject(i)))
                }
            }
            ServerSyncClientsResult(
                currentDeviceId = o.optString("current_device_id"),
                myStatus = myObj?.let(::decodeSyncClientStatus),
                clients = list,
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

    private fun JSONObject.optNullableString(key: String): String? =
        if (!has(key) || isNull(key)) null else optString(key).takeIf { it.isNotBlank() }

    private fun decodeFullDashboard(o: JSONObject): FullDashboard {
        val k = o.optJSONObject("kpis") ?: JSONObject()
        return FullDashboard(
            businessSlot = o.optString("business_slot", "default-business"),
            businessName = o.optString("business_name", "Hesabix"),
            brandName = o.optString("brand_name", o.optString("business_name", "Hesabix")),
            brandLogoMime = o.optNullableString("brand_logo_mime"),
            brandLogoBase64 = o.optNullableString("brand_logo_base64"),
            customServerUrl = o.optString("custom_server_url", ""),
            serverLoggedIn = o.optBoolean("server_logged_in", false),
            serverUserEmail = o.optNullableString("server_user_email"),
            currencyUnit = o.optString("currency_unit", "toman"),
            defaultVat = o.optString("default_vat", "10"),
            lastSyncAt = o.optNullableString("last_sync_at"),
            personsCount = o.optLong("persons_count"),
            productsCount = o.optLong("products_count"),
            documentsCount = o.optLong("documents_count"),
            pendingOps = o.optLong("pending_ops"),
            openConflicts = o.optLong("open_conflicts"),
            jalaliToday = o.optString("jalali_today"),
            isoToday = o.optString("iso_today"),
            pinSet = o.optBoolean("pin_set"),
            pinLocked = o.optBoolean("pin_locked"),
            kpis = FinancialKpis(
                totalLiquidity = k.optString("total_liquidity", "0"),
                bankTotal = k.optString("bank_total", "0"),
                cashTotal = k.optString("cash_total", "0"),
                pettyTotal = k.optString("petty_total", "0"),
                todaySales = k.optString("today_sales", "0"),
                todayExpenses = k.optString("today_expenses", "0"),
                totalSales = k.optString("total_sales", "0"),
                totalExpenses = k.optString("total_expenses", "0"),
                netProfit = k.optString("net_profit", "0"),
                receivables = k.optString("receivables", "0"),
                payables = k.optString("payables", "0"),
                checksDueSoon = k.optLong("checks_due_soon"),
                checksOverdue = k.optLong("checks_overdue"),
                lowStockCount = k.optLong("low_stock_count"),
            ),
            chart7d = decodeChart(o.optJSONArray("chart_7d") ?: JSONArray()),
            accounts = decodeAccounts(o.optJSONArray("accounts") ?: JSONArray()),
            persons = decodePersons(o.optJSONArray("persons") ?: JSONArray()),
            products = decodeProducts(o.optJSONArray("products") ?: JSONArray()),
            warehouses = decodeWarehouses(o.optJSONArray("warehouses") ?: JSONArray()),
            warehouseDocs = decodeWarehouseDocs(o.optJSONArray("warehouse_docs") ?: JSONArray()),
            banks = decodeBanks(o.optJSONArray("banks") ?: JSONArray()),
            cashRegisters = decodeCashVaults(o.optJSONArray("cash_registers") ?: JSONArray()),
            pettyCash = decodeCashVaults(o.optJSONArray("petty_cash") ?: JSONArray()),
            treasuryEntries = decodeTreasuryEntries(o.optJSONArray("treasury_entries") ?: JSONArray()),
            checks = decodeChecks(o.optJSONArray("checks") ?: JSONArray()),
            recentDocuments = decodeDocuments(o.optJSONArray("recent_documents") ?: JSONArray()),
            conflicts = decodeConflicts(o.optJSONArray("conflicts") ?: JSONArray()),
        )
    }

    private fun decodeChart(arr: JSONArray): List<ChartDayPoint> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                ChartDayPoint(
                    isoDate = o.optString("iso_date"),
                    label = o.optString("label"),
                    sales = o.optString("sales", "0"),
                    expenses = o.optString("expenses", "0"),
                ),
            )
        }
    }

    private fun decodeAccounts(arr: JSONArray): List<AccountItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                AccountItem(
                    id = o.optString("id"),
                    code = o.optString("code"),
                    name = o.optString("name"),
                    accountType = o.optString("account_type"),
                    syncState = o.optString("sync_state"),
                ),
            )
        }
    }

    private fun decodePersons(arr: JSONArray): List<PersonItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            val rolesArr = o.optJSONArray("roles") ?: JSONArray()
            val roles = buildList {
                for (j in 0 until rolesArr.length()) add(rolesArr.optString(j))
            }
            add(
                PersonItem(
                    id = o.optString("id"),
                    code = o.optString("code"),
                    aliasName = o.optString("alias_name"),
                    syncState = o.optString("sync_state"),
                    roles = roles.ifEmpty { listOf("customer") },
                    phone = o.optNullableString("phone"),
                    nationalId = o.optNullableString("national_id"),
                    address = o.optNullableString("address"),
                    balance = o.optString("balance", "0"),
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
                    salePrice = o.optString("sale_price", "0"),
                    syncState = o.optString("sync_state"),
                    itemType = o.optString("item_type", "product"),
                    purchasePrice = o.optString("purchase_price", "0"),
                    barcode = o.optNullableString("barcode"),
                    unit = o.optString("unit", "عدد"),
                    categoryName = o.optNullableString("category_name"),
                    stockQty = o.optString("stock_qty", "0"),
                    minStock = o.optString("min_stock", "0"),
                ),
            )
        }
    }

    private fun decodeWarehouses(arr: JSONArray): List<WarehouseItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(WarehouseItem(o.optString("id"), o.optString("code"), o.optString("name")))
        }
    }

    private fun decodeWarehouseDocs(arr: JSONArray): List<WarehouseDocItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                WarehouseDocItem(
                    id = o.optString("id"),
                    provisionalCode = o.optNullableString("provisional_code"),
                    docType = o.optString("doc_type"),
                    documentDate = o.optString("document_date"),
                    jalaliDate = o.optString("jalali_date"),
                    productId = o.optString("product_id"),
                    productName = o.optString("product_name"),
                    quantity = o.optString("quantity", "0"),
                    unitCost = o.optString("unit_cost", "0"),
                    notes = o.optNullableString("notes"),
                ),
            )
        }
    }

    private fun decodeBanks(arr: JSONArray): List<BankAccountItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                BankAccountItem(
                    id = o.optString("id"),
                    code = o.optString("code"),
                    name = o.optString("name"),
                    bankName = o.optNullableString("bank_name"),
                    cardNumber = o.optNullableString("card_number"),
                    shebaNumber = o.optNullableString("sheba_number"),
                    balance = o.optString("balance", "0"),
                ),
            )
        }
    }

    private fun decodeCashVaults(arr: JSONArray): List<CashVaultItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                CashVaultItem(
                    id = o.optString("id"),
                    code = o.optString("code"),
                    name = o.optString("name"),
                    holderName = o.optNullableString("holder_name"),
                    balance = o.optString("balance", "0"),
                ),
            )
        }
    }

    private fun decodeTreasuryEntries(arr: JSONArray): List<TreasuryEntryItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                TreasuryEntryItem(
                    id = o.optString("id"),
                    provisionalCode = o.optNullableString("provisional_code"),
                    entryKind = o.optString("entry_kind"),
                    entryDate = o.optString("entry_date"),
                    jalaliDate = o.optString("jalali_date"),
                    amount = o.optString("amount", "0"),
                    personName = o.optNullableString("person_name"),
                    sourceName = o.optNullableString("source_name"),
                    targetName = o.optNullableString("target_name"),
                    category = o.optNullableString("category"),
                    description = o.optNullableString("description"),
                ),
            )
        }
    }

    private fun decodeChecks(arr: JSONArray): List<CheckItem> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                CheckItem(
                    id = o.optString("id"),
                    direction = o.optString("direction"),
                    checkNumber = o.optString("check_number"),
                    sayadCode = o.optNullableString("sayad_code"),
                    bankName = o.optNullableString("bank_name"),
                    personName = o.optNullableString("person_name"),
                    bankAccountId = o.optNullableString("bank_account_id"),
                    bankAccountName = o.optNullableString("bank_account_name"),
                    issueDate = o.optString("issue_date"),
                    dueDate = o.optString("due_date"),
                    jalaliDueDate = o.optString("jalali_due_date"),
                    daysUntilDue = o.optLong("days_until_due"),
                    amount = o.optString("amount", "0"),
                    status = o.optString("status"),
                    notes = o.optNullableString("notes"),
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
                    code = o.optNullableString("code"),
                    provisionalCode = o.optNullableString("provisional_code"),
                    documentDate = o.optString("document_date"),
                    jalaliDate = o.optString("jalali_date"),
                    documentType = o.optString("document_type"),
                    description = o.optNullableString("description"),
                    syncState = o.optString("sync_state"),
                    totalDisplay = o.optString("total_display", "0"),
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

    private fun decodeTrialBalance(arr: JSONArray): List<TrialBalanceRow> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                TrialBalanceRow(
                    accountCode = o.optString("account_code"),
                    accountName = o.optString("account_name"),
                    accountType = o.optString("account_type"),
                    debit = o.optString("debit", "0"),
                    credit = o.optString("credit", "0"),
                    net = o.optString("net", "0"),
                ),
            )
        }
    }

    private fun decodePartyBalances(arr: JSONArray): List<PartyBalanceRow> = buildList {
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            add(
                PartyBalanceRow(
                    id = o.optString("id"),
                    name = o.optString("name"),
                    phone = o.optNullableString("phone"),
                    amount = o.optString("amount", "0"),
                ),
            )
        }
    }
}
