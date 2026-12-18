//! Deterministic tests for FIFO, LIFO, WeightedAverage, and negative-stock policies.

use chrono::NaiveDate;
use hesabix_core::entities::{InventoryNegativePolicy, InventoryValuationMethod};
use hesabix_core::error::DomainError;
use hesabix_core::ids::ProductId;
use hesabix_core::inventory::{StockMovement, compute_kardex};
use hesabix_core::money::{BaseMoney, CurrencyRounding, Quantity};
use rust_decimal_macros::dec;

#[test]
fn fifo_lifo_weighted_average_and_negative_block() -> Result<(), Box<dyn std::error::Error>> {
    let pid = ProductId::new_v7();
    let d1 = NaiveDate::from_ymd_opt(2026, 4, 1).ok_or("bad d1")?;
    let d2 = NaiveDate::from_ymd_opt(2026, 4, 2).ok_or("bad d2")?;
    let d3 = NaiveDate::from_ymd_opt(2026, 4, 3).ok_or("bad d3")?;

    let movements = vec![
        StockMovement {
            date: d1,
            product_id: pid,
            quantity_delta: Quantity::from_decimal(dec!(10)),
            unit_cost_base: Some(BaseMoney::from_decimal(dec!(100))),
            reference: "RC-1".to_owned(),
        },
        StockMovement {
            date: d2,
            product_id: pid,
            quantity_delta: Quantity::from_decimal(dec!(10)),
            unit_cost_base: Some(BaseMoney::from_decimal(dec!(200))),
            reference: "RC-2".to_owned(),
        },
        StockMovement {
            date: d3,
            product_id: pid,
            quantity_delta: Quantity::from_decimal(dec!(-15)),
            unit_cost_base: None,
            reference: "IS-1".to_owned(),
        },
    ];

    let fifo = compute_kardex(
        pid,
        InventoryValuationMethod::Fifo,
        InventoryNegativePolicy::Block,
        2,
        CurrencyRounding::HalfAwayFromZero,
        &movements,
    )?;
    // FIFO issues 10*100 + 5*200 = 2000; remaining 5*200 = 1000.
    assert_eq!(fifo.entries[2].total_cost_base.value(), dec!(2000));
    assert_eq!(fifo.ending_qty.value(), dec!(5));
    assert_eq!(fifo.ending_value_base.value(), dec!(1000));

    let lifo = compute_kardex(
        pid,
        InventoryValuationMethod::Lifo,
        InventoryNegativePolicy::Block,
        2,
        CurrencyRounding::HalfAwayFromZero,
        &movements,
    )?;
    // LIFO issues 10*200 + 5*100 = 2500; remaining 5*100 = 500.
    assert_eq!(lifo.entries[2].total_cost_base.value(), dec!(2500));
    assert_eq!(lifo.ending_qty.value(), dec!(5));
    assert_eq!(lifo.ending_value_base.value(), dec!(500));

    let wa = compute_kardex(
        pid,
        InventoryValuationMethod::WeightedAverage,
        InventoryNegativePolicy::Block,
        2,
        CurrencyRounding::HalfAwayFromZero,
        &movements,
    )?;
    // WA avg = 3000/20 = 150; issue 15*150 = 2250; remaining 750.
    assert_eq!(wa.entries[2].total_cost_base.value(), dec!(2250));
    assert_eq!(wa.ending_value_base.value(), dec!(750));

    // Negative stock blocked under Block policy.
    let over_issue = vec![
        movements[0].clone(),
        StockMovement {
            date: d2,
            product_id: pid,
            quantity_delta: Quantity::from_decimal(dec!(-11)),
            unit_cost_base: None,
            reference: "IS-OVER".to_owned(),
        },
    ];
    let res = compute_kardex(
        pid,
        InventoryValuationMethod::Fifo,
        InventoryNegativePolicy::Block,
        2,
        CurrencyRounding::HalfAwayFromZero,
        &over_issue,
    );
    assert!(matches!(res, Err(DomainError::InsufficientStock { .. })));
    Ok(())
}
