package ir.hesabix.app.util

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import java.math.BigDecimal
import java.math.RoundingMode
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Locale

object Formatters {
    private val PERSIAN_DIGITS = charArrayOf('۰', '۱', '۲', '۳', '۴', '۵', '۶', '۷', '۸', '۹')
    private val TEN = BigDecimal(10)

    fun isoDateWithOffset(days: Int): String {
        val cal = Calendar.getInstance()
        cal.add(Calendar.DAY_OF_YEAR, days)
        return SimpleDateFormat("yyyy-MM-dd", Locale.US).format(cal.time)
    }

    /**
     * Converts a user-entered decimal amount (in Toman when [isToman] is true, else Rial)
     * into an exact Rial string using BigDecimal (zero floating-point error).
     */
    fun toRialAmount(rawInput: String, isToman: Boolean): String {
        val v = parseBigDecimalOrZero(rawInput)
        val rial = if (isToman) v.multiply(TEN) else v
        return rial.stripTrailingZeros().toPlainString()
    }

    fun toPersianDigits(raw: String): String = buildString(raw.length) {
        for (ch in raw) {
            if (ch in '0'..'9') {
                append(PERSIAN_DIGITS[ch - '0'])
            } else {
                append(ch)
            }
        }
    }

    fun toAsciiDigits(raw: String): String = buildString(raw.length) {
        for (ch in raw) {
            when (ch) {
                in '۰'..'۹' -> append(('0'.code + (ch.code - '۰'.code)).toChar())
                in '٠'..'٩' -> append(('0'.code + (ch.code - '٠'.code)).toChar())
                '٬', ',' -> {}
                '٫' -> append('.')
                else -> append(ch)
            }
        }
    }

    fun parseBigDecimalOrZero(raw: String): BigDecimal =
        runCatching { BigDecimal(toAsciiDigits(raw.trim())) }.getOrElse { BigDecimal.ZERO }

    /**
     * Exact string-based monetary formatter using BigDecimal (never Double/Float).
     * When [isToman] is true, divides the stored Rial amount by 10 cleanly.
     */
    fun formatMoney(
        rawRial: String,
        isToman: Boolean,
        isPersian: Boolean,
        showUnit: Boolean = true,
    ): String {
        val value = parseBigDecimalOrZero(rawRial)
        val scaled = if (isToman) {
            value.divide(TEN, 0, RoundingMode.HALF_UP)
        } else {
            value.setScale(0, RoundingMode.HALF_UP)
        }
        val syms = DecimalFormatSymbols(Locale.US).apply {
            groupingSeparator = if (isPersian) '٬' else ','
        }
        val df = DecimalFormat("#,##0", syms)
        val numStr = df.format(scaled)
        val localized = if (isPersian) toPersianDigits(numStr) else numStr
        if (!showUnit) return localized
        val unit = when {
            isPersian && isToman -> "تومان"
            isPersian -> "ریال"
            isToman -> "IRT"
            else -> "IRR"
        }
        return "$localized $unit"
    }

    fun formatCompactDecimal(raw: String, isPersian: Boolean): String {
        val v = parseBigDecimalOrZero(raw).stripTrailingZeros()
        val s = if (v.compareTo(BigDecimal.ZERO) == 0) "0" else v.toPlainString()
        return if (isPersian) toPersianDigits(s) else s
    }

    fun invoiceKindLabel(kind: String, isPersian: Boolean): String = when (kind) {
        "invoice_sales" -> if (isPersian) "فروش" else "Sales"
        "invoice_purchase" -> if (isPersian) "خرید" else "Purchase"
        "invoice_sales_return" -> if (isPersian) "برگشت فروش" else "Sales Return"
        "invoice_purchase_return" -> if (isPersian) "برگشت خرید" else "Purchase Return"
        "invoice_proforma" -> if (isPersian) "پیش‌فاکتور" else "Proforma"
        "invoice_wastage" -> if (isPersian) "ضایعات" else "Wastage"
        "invoice_transfer" -> if (isPersian) "انتقال" else "Transfer"
        "receipt" -> if (isPersian) "دریافت" else "Receipt"
        "payment" -> if (isPersian) "پرداخت" else "Payment"
        "expense" -> if (isPersian) "هزینه" else "Expense"
        "income" -> if (isPersian) "درآمد" else "Income"
        "transfer" -> if (isPersian) "انتقال وجه" else "Transfer"
        "manual_journal" -> if (isPersian) "سند حسابداری" else "Journal"
        else -> kind
    }

    fun checkStatusLabel(status: String, isPersian: Boolean): String = when (status) {
        "in_hand" -> if (isPersian) "نزد صندوق" else "In Hand"
        "deposited" -> if (isPersian) "واگذار به بانک" else "Deposited"
        "cleared" -> if (isPersian) "وصول شده" else "Cleared"
        "bounced" -> if (isPersian) "برگشتی" else "Bounced"
        "endorsed" -> if (isPersian) "خرج شده" else "Endorsed"
        "cancelled" -> if (isPersian) "باطل شده" else "Cancelled"
        else -> status
    }

    fun shareText(context: Context, title: String, body: String) {
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_SUBJECT, title)
            putExtra(Intent.EXTRA_TEXT, body)
        }
        runCatching { context.startActivity(Intent.createChooser(intent, title)) }
    }

    fun dialPhone(context: Context, phone: String) {
        val cleaned = phone.filter { it.isDigit() || it == '+' }
        if (cleaned.isEmpty()) return
        runCatching {
            context.startActivity(Intent(Intent.ACTION_DIAL, Uri.parse("tel:$cleaned")))
        }
    }

    fun composeSms(context: Context, phone: String, message: String) {
        val cleaned = phone.filter { it.isDigit() || it == '+' }
        if (cleaned.isEmpty()) return
        val intent = Intent(Intent.ACTION_SENDTO, Uri.parse("smsto:$cleaned")).apply {
            putExtra("sms_body", message)
        }
        runCatching { context.startActivity(intent) }
    }

    fun copyToClipboard(context: Context, label: String, text: String) {
        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        cm?.setPrimaryClip(ClipData.newPlainText(label, text))
    }
}
