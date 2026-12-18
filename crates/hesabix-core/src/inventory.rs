//! Pure inventory costing and Kardex valuation engine (`FIFO`, `LIFO`, `WeightedAverage`).

use crate::entities::{InventoryNegativePolicy, InventoryValuationMethod};
use crate::error::DomainError;
use crate::ids::{InventoryLotId, ProductId};
use crate::money::{BaseMoney, CurrencyRounding, Quantity};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Inbound or outbound stock movement event for Kardex calculation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockMovement {
    /// Movement date.
    pub date: NaiveDate,
    /// Product identifier.
    pub product_id: ProductId,
    /// Positive for receipt/in, negative for issue/out.
    pub quantity_delta: Quantity,
    /// Unit cost for inbound movements (ignored for outbound COGS calculation).
    pub unit_cost_base: Option<BaseMoney>,
    /// Optional document reference string.
    pub reference: String,
}

/// Open valuation lot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryLot {
    /// Lot identifier.
    pub id: InventoryLotId,
    /// Acquisition date.
    pub acquired_date: NaiveDate,
    /// Remaining quantity in lot.
    pub remaining_qty: Quantity,
    /// Unit cost in base currency.
    pub unit_cost_base: BaseMoney,
}

/// Single calculated row in a product's Kardex ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KardexEntry {
    /// Date of movement.
    pub date: NaiveDate,
    /// Reference code.
    pub reference: String,
    /// Movement signed quantity.
    pub quantity_delta: Quantity,
    /// Computed unit cost in base currency.
    pub unit_cost_base: BaseMoney,
    /// Computed total cost in base currency (`abs(qty) * unit_cost_base`).
    pub total_cost_base: BaseMoney,
    /// Running balance quantity after movement.
    pub balance_qty: Quantity,
    /// Running inventory valuation after movement.
    pub balance_value_base: BaseMoney,
    /// True if movement dropped stock below zero under `Warn` policy.
    pub negative_warning: bool,
}

/// Output of running the Kardex engine over an ordered stream of movements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KardexResult {
    /// Chronological Kardex rows.
    pub entries: Vec<KardexEntry>,
    /// Remaining open lots (`FIFO`/`LIFO` modes; empty for `WeightedAverage`).
    pub open_lots: Vec<InventoryLot>,
    /// Final stock quantity.
    pub ending_qty: Quantity,
    /// Final stock value in base currency.
    pub ending_value_base: BaseMoney,
}

/// Computes Kardex rows, running balances, and COGS using the selected valuation method.
pub fn compute_kardex(
    product_id: ProductId,
    method: InventoryValuationMethod,
    negative_policy: InventoryNegativePolicy,
    base_decimal_places: u32,
    strategy: CurrencyRounding,
    movements: &[StockMovement],
) -> Result<KardexResult, DomainError> {
    let mut lots: VecDeque<InventoryLot> = VecDeque::new();
    let mut entries: Vec<KardexEntry> = Vec::with_capacity(movements.len());
    let mut balance_qty = Decimal::ZERO;
    let mut balance_val = Decimal::ZERO;
    let mut wa_last_cost = Decimal::ZERO;

    for mv in movements {
        let delta = mv.quantity_delta.value();
        if delta == Decimal::ZERO {
            continue;
        }
        if delta > Decimal::ZERO {
            let unit_cost = mv.unit_cost_base.unwrap_or(BaseMoney::ZERO).value();
            let total_cost = delta
                .checked_mul(unit_cost)
                .ok_or(DomainError::ArithmeticOverflow)?;
            let total_rounded = BaseMoney(total_cost).round_dp_with(base_decimal_places, strategy);
            balance_qty = balance_qty
                .checked_add(delta)
                .ok_or(DomainError::ArithmeticOverflow)?;
            balance_val = balance_val
                .checked_add(total_rounded.value())
                .ok_or(DomainError::ArithmeticOverflow)?;
            if method == InventoryValuationMethod::WeightedAverage {
                wa_last_cost = if balance_qty > Decimal::ZERO {
                    balance_val
                        .checked_div(balance_qty)
                        .ok_or(DomainError::DivisionByZero)?
                } else {
                    unit_cost
                };
            } else {
                lots.push_back(InventoryLot {
                    id: InventoryLotId::new_v7(),
                    acquired_date: mv.date,
                    remaining_qty: Quantity::from_decimal(delta),
                    unit_cost_base: BaseMoney::from_decimal(unit_cost),
                });
            }
            entries.push(KardexEntry {
                date: mv.date,
                reference: mv.reference.clone(),
                quantity_delta: mv.quantity_delta,
                unit_cost_base: BaseMoney::from_decimal(unit_cost),
                total_cost_base: total_rounded,
                balance_qty: Quantity::from_decimal(balance_qty),
                balance_value_base: BaseMoney::from_decimal(balance_val),
                negative_warning: false,
            });
        } else {
            let requested = delta.abs();
            let mut negative_warning = false;
            if requested > balance_qty {
                match negative_policy {
                    InventoryNegativePolicy::Block => {
                        return Err(DomainError::InsufficientStock {
                            product_id: product_id.to_string(),
                            available: balance_qty,
                            requested,
                        });
                    }
                    InventoryNegativePolicy::Warn => {
                        negative_warning = true;
                    }
                    InventoryNegativePolicy::Allow => {}
                }
            }

            let out_cost = match method {
                InventoryValuationMethod::WeightedAverage => requested
                    .checked_mul(wa_last_cost)
                    .ok_or(DomainError::ArithmeticOverflow)?,
                InventoryValuationMethod::Fifo | InventoryValuationMethod::Lifo => {
                    let mut remaining = requested;
                    let mut cost_acc = Decimal::ZERO;
                    while remaining > Decimal::ZERO {
                        let maybe_lot = if method == InventoryValuationMethod::Fifo {
                            lots.front_mut()
                        } else {
                            lots.back_mut()
                        };
                        let Some(lot) = maybe_lot else {
                            // Allowed negative stock uses last known average cost (0 if none).
                            let fallback = wa_last_cost;
                            cost_acc = cost_acc
                                .checked_add(
                                    remaining
                                        .checked_mul(fallback)
                                        .ok_or(DomainError::ArithmeticOverflow)?,
                                )
                                .ok_or(DomainError::ArithmeticOverflow)?;
                            break;
                        };
                        let lot_avail = lot.remaining_qty.value();
                        let take = lot_avail.min(remaining);
                        wa_last_cost = lot.unit_cost_base.value();
                        cost_acc = cost_acc
                            .checked_add(
                                take.checked_mul(lot.unit_cost_base.value())
                                    .ok_or(DomainError::ArithmeticOverflow)?,
                            )
                            .ok_or(DomainError::ArithmeticOverflow)?;
                        lot.remaining_qty = Quantity::from_decimal(lot_avail - take);
                        remaining -= take;
                        if lot.remaining_qty.value() == Decimal::ZERO {
                            if method == InventoryValuationMethod::Fifo {
                                lots.pop_front();
                            } else {
                                lots.pop_back();
                            }
                        }
                    }
                    cost_acc
                }
            };

            let total_rounded = BaseMoney(out_cost).round_dp_with(base_decimal_places, strategy);
            let unit_cogs = total_rounded
                .value()
                .checked_div(requested)
                .ok_or(DomainError::DivisionByZero)?;
            balance_qty = balance_qty
                .checked_sub(requested)
                .ok_or(DomainError::ArithmeticOverflow)?;
            balance_val = balance_val
                .checked_sub(total_rounded.value())
                .ok_or(DomainError::ArithmeticOverflow)?;

            entries.push(KardexEntry {
                date: mv.date,
                reference: mv.reference.clone(),
                quantity_delta: mv.quantity_delta,
                unit_cost_base: BaseMoney(unit_cogs).round_dp_with(6, strategy),
                total_cost_base: total_rounded,
                balance_qty: Quantity::from_decimal(balance_qty),
                balance_value_base: BaseMoney::from_decimal(balance_val),
                negative_warning,
            });
        }
    }

    Ok(KardexResult {
        entries,
        open_lots: lots.into_iter().collect(),
        ending_qty: Quantity::from_decimal(balance_qty),
        ending_value_base: BaseMoney::from_decimal(balance_val),
    })
}
