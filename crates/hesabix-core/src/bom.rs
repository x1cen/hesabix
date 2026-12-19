//! Exact `rust_decimal` Bill of Materials (BOM) requirement explosion and costing (`Wave 3`).

use crate::ids::ProductId;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Single raw-material component inside a Bill of Materials.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomComponentInput {
    /// Component product ID.
    pub component_product_id: ProductId,
    /// Quantity needed per 1 unit of finished product.
    pub qty_per_unit: Decimal,
    /// Scrap/waste percentage (`0..=100`).
    pub waste_percent: Decimal,
    /// Unit cost of the component.
    pub unit_cost: Decimal,
}

/// Expanded material requirement for a production batch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomRequirementLine {
    /// Component product ID.
    pub component_product_id: ProductId,
    /// Gross quantity required including waste allowance.
    pub required_qty: Decimal,
    /// Total component cost for this batch.
    pub total_cost: Decimal,
}

/// Complete BOM batch requirement and unit cost calculation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomExplosionResult {
    /// Expanded component requirements.
    pub lines: Vec<BomRequirementLine>,
    /// Total raw-material cost across batch.
    pub total_material_cost: Decimal,
    /// Overhead cost allocated to batch.
    pub overhead_cost: Decimal,
    /// Total batch cost (`material + overhead`).
    pub total_batch_cost: Decimal,
    /// Finished-good unit cost (`total_batch_cost / output_qty`).
    pub finished_unit_cost: Decimal,
}

/// Computes exact BOM raw-material quantities (with waste %) and finished-good unit cost.
pub fn compute_bom_requirements(
    output_qty: Decimal,
    overhead_cost: Decimal,
    components: &[BomComponentInput],
) -> Result<BomExplosionResult, String> {
    if output_qty <= Decimal::ZERO {
        return Err("output_qty must be positive".to_owned());
    }
    let hundred = Decimal::from(100);
    let mut lines = Vec::with_capacity(components.len());
    let mut total_material = Decimal::ZERO;
    for c in components {
        if c.qty_per_unit <= Decimal::ZERO {
            return Err("component qty_per_unit must be positive".to_owned());
        }
        let waste_factor = Decimal::ONE + (c.waste_percent.max(Decimal::ZERO) / hundred);
        let req_qty = (output_qty * c.qty_per_unit * waste_factor).round_dp(6);
        let cost = (req_qty * c.unit_cost.max(Decimal::ZERO)).round_dp(2);
        total_material += cost;
        lines.push(BomRequirementLine {
            component_product_id: c.component_product_id,
            required_qty: req_qty,
            total_cost: cost,
        });
    }
    let total_batch = total_material + overhead_cost.max(Decimal::ZERO);
    let unit_cost = (total_batch / output_qty).round_dp(4);
    Ok(BomExplosionResult {
        lines,
        total_material_cost: total_material,
        overhead_cost: overhead_cost.max(Decimal::ZERO),
        total_batch_cost: total_batch,
        finished_unit_cost: unit_cost,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bom_explosion_applies_waste_and_overhead() -> Result<(), Box<dyn std::error::Error>> {
        let res = compute_bom_requirements(
            Decimal::from(10),
            Decimal::from(50_000),
            &[BomComponentInput {
                component_product_id: ProductId::new_v7(),
                qty_per_unit: Decimal::from(2),
                waste_percent: Decimal::from(5),
                unit_cost: Decimal::from(10_000),
            }],
        )?;
        assert_eq!(res.lines[0].required_qty, Decimal::from(21));
        assert_eq!(res.total_material_cost, Decimal::from(210_000));
        assert_eq!(res.total_batch_cost, Decimal::from(260_000));
        assert_eq!(res.finished_unit_cost, Decimal::from(26_000));
        Ok(())
    }
}
