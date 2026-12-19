//! Explicit Persian-to-ASCII legacy enum mapping tables (`Plan 009`).

/// Maps legacy Persian or English business type labels to ASCII v2 codes.
#[must_use]
pub fn map_business_type(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "حقیقی" | "individual" | "person" => Some("individual"),
        "حقوقی" | "company" | "legal" => Some("company"),
        "فروشگاهی" | "retail" | "shop" => Some("retail"),
        "تولیدی" | "manufacturing" => Some("manufacturing"),
        "خدماتی" | "service" => Some("service"),
        _ => None,
    }
}

/// Maps legacy Persian or English business field labels to ASCII v2 codes.
#[must_use]
pub fn map_business_field(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "بازرگانی" | "trading" | "commerce" => Some("trading"),
        "تولیدی" | "manufacturing" | "production" => Some("manufacturing"),
        "خدماتی" | "services" | "service" => Some("services"),
        "فناوری اطلاعات" | "it" | "software" => Some("software"),
        "عمومی" | "general" => Some("general"),
        _ => None,
    }
}

/// Maps legacy Persian or English person type labels to ASCII v2 codes.
#[must_use]
pub fn map_person_type(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "حقیقی" | "individual" | "natural" => Some("individual"),
        "حقوقی" | "legal" | "company" => Some("legal"),
        _ => None,
    }
}

/// Maps legacy Persian or English product item type labels to ASCII v2 codes.
#[must_use]
pub fn map_product_item_type(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "کالا" | "goods" | "product" => Some("goods"),
        "خدمات" | "خدمت" | "service" => Some("service"),
        _ => None,
    }
}

/// Maps legacy Persian or English document types to ASCII v2 `documents.doc_type` values.
#[must_use]
pub fn map_document_type(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "سند حسابداری" | "سند دستی" | "journal" => Some("journal"),
        "افتتاحیه" | "opening" | "opening_balance" => Some("opening_balance"),
        "فروش" | "invoice_sales" | "sales" => Some("invoice_sales"),
        "خرید" | "invoice_purchase" | "purchase" => Some("invoice_purchase"),
        "برگشت از فروش" | "sales_return" | "invoice_sales_return" => {
            Some("invoice_sales_return")
        }
        "برگشت از خرید" | "purchase_return" | "invoice_purchase_return" => {
            Some("invoice_purchase_return")
        }
        "دریافت" | "receipt" => Some("receipt"),
        "پرداخت" | "payment" => Some("payment"),
        "انتقال" | "transfer" => Some("transfer"),
        _ => None,
    }
}
