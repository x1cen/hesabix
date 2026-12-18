//! Central classification & redaction gate protecting sensitive records across all sinks (`R-14`, `S6 I4`).

use serde::{Deserialize, Serialize};

/// Sensitivity level attached to Office Automation and future enterprise records.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationLevel {
    /// Standard unrestricted business record.
    #[default]
    Public,
    /// Visible to authenticated internal members with module permission.
    Internal,
    /// Restricted — excluded from emails, external exports, webhooks, and AI/MCP summaries.
    Confidential,
    /// Top-restricted — requires explicit clearance AND excluded from all external/AI sinks.
    Secret,
}

/// Data sink where classified records could accidentally leak.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataSink {
    /// Standard authenticated UI listing.
    UiList,
    /// Local or server FTS search index.
    SearchIndex,
    /// Outbound email dispatch.
    Email,
    /// Inter-organizational ECE exchange/export.
    EceExport,
    /// AI/LLM prompt context or MCP tool response.
    AiMcpSummary,
    /// Outbound tenant webhook.
    Webhook,
}

/// Returns `true` if a principal with `user_clearance` may view an item of `item_level` inside `sink`.
///
/// `Confidential` and `Secret` records are **always** blocked from outbound email, ECE export,
/// AI/MCP summarization, and webhooks regardless of caller clearance (`R-14`).
#[must_use]
pub fn allow_sink(
    item_level: ClassificationLevel,
    user_clearance: ClassificationLevel,
    sink: DataSink,
) -> bool {
    if item_level > user_clearance {
        return false;
    }
    match sink {
        DataSink::UiList | DataSink::SearchIndex => true,
        DataSink::Email | DataSink::EceExport | DataSink::AiMcpSummary | DataSink::Webhook => {
            matches!(
                item_level,
                ClassificationLevel::Public | ClassificationLevel::Internal
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classified_records_blocked_from_external_and_ai_sinks() {
        for sink in [
            DataSink::Email,
            DataSink::EceExport,
            DataSink::AiMcpSummary,
            DataSink::Webhook,
        ] {
            assert!(allow_sink(
                ClassificationLevel::Public,
                ClassificationLevel::Secret,
                sink
            ));
            assert!(allow_sink(
                ClassificationLevel::Internal,
                ClassificationLevel::Secret,
                sink
            ));
            assert!(!allow_sink(
                ClassificationLevel::Confidential,
                ClassificationLevel::Secret,
                sink
            ));
            assert!(!allow_sink(
                ClassificationLevel::Secret,
                ClassificationLevel::Secret,
                sink
            ));
        }
        assert!(allow_sink(
            ClassificationLevel::Confidential,
            ClassificationLevel::Confidential,
            DataSink::UiList
        ));
        assert!(!allow_sink(
            ClassificationLevel::Secret,
            ClassificationLevel::Confidential,
            DataSink::UiList
        ));
    }
}
