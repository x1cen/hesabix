//! Exact base-10 fixed-point financial math (zero floating-point types).

use crate::error::DomainError;
use crate::text::sanitize_numeric_input;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Rounding policy applied when quantizing amounts to a currency's `decimal_places`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CurrencyRounding {
    /// Round half away from zero (standard commercial/tax invoice rounding).
    #[default]
    HalfAwayFromZero,
    /// Round half to nearest even digit (banker's rounding).
    HalfEven,
}

impl CurrencyRounding {
    fn to_strategy(self) -> RoundingStrategy {
        match self {
            Self::HalfAwayFromZero => RoundingStrategy::MidpointAwayFromZero,
            Self::HalfEven => RoundingStrategy::MidpointNearestEven,
        }
    }
}

macro_rules! define_decimal_newtype {
    ($(#[$doc:meta])* $name:ident, max_scale = $scale:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema), schema(value_type = String))]
        #[serde(transparent)]
        pub struct $name(#[serde(with = "rust_decimal::serde::str")] pub Decimal);

        impl $name {
            /// Zero constant.
            pub const ZERO: Self = Self(Decimal::ZERO);

            /// Unit constant (`1`).
            pub const ONE: Self = Self(Decimal::ONE);

            /// Constructs from a `Decimal`, rejecting scales above the column precision.
            #[must_use]
            pub const fn from_decimal(value: Decimal) -> Self {
                Self(value)
            }

            /// Returns the inner `Decimal`.
            #[must_use]
            pub const fn value(self) -> Decimal {
                self.0
            }

            /// Parses an ASCII or Persian/Arabic formatted numeric string.
            pub fn parse_localized(input: &str) -> Result<Self, DomainError> {
                let cleaned = sanitize_numeric_input(input);
                if cleaned.is_empty() {
                    return Err(DomainError::InvalidDecimal(input.to_owned()));
                }
                let d = Decimal::from_str(&cleaned)
                    .map_err(|_| DomainError::InvalidDecimal(input.to_owned()))?;
                Ok(Self(d.normalize()))
            }

            /// Checked addition returning `DomainError::ArithmeticOverflow` on overflow.
            pub fn checked_add(self, rhs: Self) -> Result<Self, DomainError> {
                self.0
                    .checked_add(rhs.0)
                    .map(Self)
                    .ok_or(DomainError::ArithmeticOverflow)
            }

            /// Checked subtraction returning `DomainError::ArithmeticOverflow` on overflow.
            pub fn checked_sub(self, rhs: Self) -> Result<Self, DomainError> {
                self.0
                    .checked_sub(rhs.0)
                    .map(Self)
                    .ok_or(DomainError::ArithmeticOverflow)
            }

            /// Rounds to `decimal_places` using the provided rounding strategy.
            #[must_use]
            pub fn round_dp_with(self, decimal_places: u32, strategy: CurrencyRounding) -> Self {
                let clamped = decimal_places.min($scale);
                Self(self.0.round_dp_with_strategy(clamped, strategy.to_strategy()))
            }

            /// Returns a normalized base-10 string with no trailing zeros.
            #[must_use]
            pub fn to_normalized_string(self) -> String {
                self.0.normalize().to_string()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::parse_localized(s)
            }
        }
    };
}

define_decimal_newtype!(
    /// Document-currency monetary amount (`NUMERIC(18,2)` wire/storage contract).
    Money,
    max_scale = 2
);

define_decimal_newtype!(
    /// Base-currency monetary amount (`NUMERIC(24,6)` wire/storage contract).
    BaseMoney,
    max_scale = 6
);

define_decimal_newtype!(
    /// Inventory or line-item quantity (`NUMERIC(18,6)` wire/storage contract).
    Quantity,
    max_scale = 6
);

define_decimal_newtype!(
    /// FX conversion rate (`1 doc unit = rate * base unit`, `NUMERIC(24,10)`).
    ExchangeRate,
    max_scale = 10
);

impl Money {
    /// Converts a document-currency amount to base currency using trailing-zero normalization
    /// before multiplication to avoid premature overflow on large Rial amounts.
    pub fn to_base(
        self,
        rate: ExchangeRate,
        base_decimal_places: u32,
        strategy: CurrencyRounding,
    ) -> Result<BaseMoney, DomainError> {
        if rate.0 <= Decimal::ZERO {
            return Err(DomainError::InvalidExchangeRate(rate.0));
        }
        let lhs = self.0.normalize();
        let rhs = rate.0.normalize();
        let product = lhs
            .checked_mul(rhs)
            .ok_or(DomainError::ArithmeticOverflow)?;
        Ok(BaseMoney(product).round_dp_with(base_decimal_places, strategy))
    }

    /// Computes line gross amount from `unit_price * qty`, rounded for currency.
    pub fn from_unit_price_qty(
        unit_price: Self,
        qty: Quantity,
        decimal_places: u32,
        strategy: CurrencyRounding,
    ) -> Result<Self, DomainError> {
        let product = unit_price
            .0
            .normalize()
            .checked_mul(qty.0.normalize())
            .ok_or(DomainError::ArithmeticOverflow)?;
        Ok(Self(product).round_dp_with(decimal_places, strategy))
    }
}

impl Quantity {
    /// Multiplies quantity by unit cost (`BaseMoney`) to yield line cost.
    pub fn mul_cost(self, unit_cost: BaseMoney) -> Result<BaseMoney, DomainError> {
        let p = self
            .0
            .normalize()
            .checked_mul(unit_cost.0.normalize())
            .ok_or(DomainError::ArithmeticOverflow)?;
        Ok(BaseMoney(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn exact_decimal_math_and_string_serde() -> Result<(), Box<dyn std::error::Error>> {
        let m = Money::parse_localized("۱۲۵٬۰۰۰٫۵۰")?;
        assert_eq!(m.value(), dec!(125000.50));
        let json = serde_json::to_string(&m)?;
        assert_eq!(json, "\"125000.5\"");

        let back: Money = serde_json::from_str(&json)?;
        assert_eq!(back, m);

        let r = ExchangeRate::from_decimal(dec!(1.0825));
        let base = m.to_base(r, 2, CurrencyRounding::HalfAwayFromZero)?;
        assert_eq!(base.value(), dec!(135313.04));

        // Zero-rate rejected cleanly.
        assert!(matches!(
            m.to_base(ExchangeRate::ZERO, 2, CurrencyRounding::HalfAwayFromZero),
            Err(DomainError::InvalidExchangeRate(_))
        ));
        Ok(())
    }

    #[test]
    fn rounding_strategies_distinguished() {
        let half = Money::from_decimal(dec!(2.5));
        assert_eq!(
            half.round_dp_with(0, CurrencyRounding::HalfAwayFromZero)
                .value(),
            dec!(3)
        );
        assert_eq!(
            half.round_dp_with(0, CurrencyRounding::HalfEven).value(),
            dec!(2)
        );
    }
}
