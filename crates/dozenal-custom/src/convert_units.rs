//! The tool `dozenal_convert_units`.

use dozenal_core::{
    Dialect, FeetInchesConversion, FormatOptions, TgmGravity, UnitConversionResult, convert_unit,
    dozenal_feet_to_feet_inches, feet_inches_to_dozenal,
};
use mcpref_core::CallContext;
use mcpref_tools::{ReadTool, Registry, Structured, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Adds the tool to the server.
pub fn register(registry: &mut Registry) {
    registry.read(Tool);
}

struct Tool;

/// Mode of unit conversion.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
enum ConversionMode {
    /// Convert between SI, Imperial, Typography, and TGM units (e.g., `m` <-> `grafut`, `in` <-> `pt`).
    #[default]
    Unit,
    /// Convert carpentry feet and inches (`feet`, `inches`) into exact dozenal feet (`5;Ɛ`).
    FeetInchesToDozenal,
    /// Convert dozenal feet (`dozenal_feet`, e.g. `"5;ᘔ6"`) back into feet and inches.
    DozenalToFeetInches,
}

/// Arguments for dozenal metrology and carpentry conversions.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    /// Conversion mode (`unit`, `feet-inches-to-dozenal`, or `dozenal-to-feet-inches`).
    #[serde(default)]
    mode: ConversionMode,
    /// Decimal magnitude for `unit` mode.
    value: Option<f64>,
    /// Source unit for `unit` mode (`s`, `min`, `hr`, `tim`, `m`, `cm`, `mm`, `in`, `ft`, `yd`, `pt`, `pica`, `grafut`, `L`, `mL`, `gal`, `volm`, `kg`, `g`, `lb`, `oz`, `maz`, `emomaz`, `J`, `kJ`, `werg`).
    from_unit: Option<String>,
    /// Target unit for `unit` mode.
    to_unit: Option<String>,
    /// Whole feet for `feet-inches-to-dozenal` mode.
    feet: Option<i64>,
    /// Inches string (decimal or fraction, e.g., `"10.5"` or `"11"`) for `feet-inches-to-dozenal` mode.
    inches: Option<String>,
    /// Dozenal feet string (e.g., `"5;Ɛ"` or `"5;ᘔ6"`) for `dozenal-to-feet-inches` mode.
    dozenal_feet: Option<String>,
    /// TGM gravity baseline (`pendlebury` = 9.81 m/s^2, `iso-standard` = 9.80665 m/s^2).
    #[serde(default)]
    tgm_gravity: TgmGravity,
    /// Transdecimal glyph dialect for base-12 output (defaults to `ᘔ`/`Ɛ`).
    #[serde(default)]
    dialect: Dialect,
    /// Fractional precision for base-12 output (defaults to `6`, max `32`).
    #[serde(default = "default_precision")]
    precision: usize,
}

const fn default_precision() -> usize {
    6
}

/// Structured output for unit or carpentry conversion.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
struct Output {
    /// Result when `mode` is `unit`.
    unit_conversion: Option<UnitConversionResult>,
    /// Result when `mode` is carpentry feet/inches conversion.
    feet_inches: Option<FeetInchesConversion>,
}

impl ReadTool for Tool {
    const NAME: &'static str = "dozenal_convert_units";
    const DESCRIPTION: &'static str = "Converts measurements across SI, Imperial, Typography \
        (points/picas), and coherent TGM dozenal metrology (tim, grafut, volm, maz, werg), or \
        converts carpentry feet-and-inches to and from exact single-number dozenal feet (e.g., \
        5 ft 11 in = 5;Ɛ ft).";
    const OPEN_WORLD: bool = false;
    type Input = Input;
    type Output = Structured<Output>;

    fn sample() -> Input {
        Input {
            mode: ConversionMode::FeetInchesToDozenal,
            value: None,
            from_unit: None,
            to_unit: None,
            feet: Some(5),
            inches: Some("11".to_owned()),
            dozenal_feet: None,
            tgm_gravity: TgmGravity::Pendlebury,
            dialect: Dialect::Syllabics,
            precision: 6,
        }
    }

    async fn run(&self, input: Input, _: CallContext) -> Result<Structured<Output>, ToolError> {
        if input.precision > 32 {
            return Err(ToolError::new(
                "precision must be at most 32; choose a value in 0..=32",
            ));
        }
        let options = FormatOptions {
            dialect: input.dialect,
            precision: input.precision,
            ..FormatOptions::default()
        };
        match input.mode {
            ConversionMode::Unit => {
                let value = input.value.ok_or_else(|| {
                    ToolError::new("missing 'value'; supply a decimal number for unit mode")
                })?;
                let from = input.from_unit.as_deref().ok_or_else(|| {
                    ToolError::new("missing 'from_unit'; supply a source unit such as 'm' or 'grafut'")
                })?;
                let to = input.to_unit.as_deref().ok_or_else(|| {
                    ToolError::new("missing 'to_unit'; supply a target unit such as 'grafut' or 'm'")
                })?;
                let res = convert_unit(value, from, to, input.tgm_gravity, &options)
                    .map_err(|err| ToolError::new(err.to_string()))?;
                Ok(Structured(Output {
                    unit_conversion: Some(res),
                    feet_inches: None,
                }))
            },
            ConversionMode::FeetInchesToDozenal => {
                let feet = input.feet.ok_or_else(|| {
                    ToolError::new("missing 'feet'; supply whole feet for feet-inches-to-dozenal mode")
                })?;
                let inches = input.inches.as_deref().unwrap_or("0");
                let res = feet_inches_to_dozenal(feet, inches, &options)
                    .map_err(|err| ToolError::new(err.to_string()))?;
                Ok(Structured(Output {
                    unit_conversion: None,
                    feet_inches: Some(res),
                }))
            },
            ConversionMode::DozenalToFeetInches => {
                let doz = input.dozenal_feet.as_deref().ok_or_else(|| {
                    ToolError::new(
                        "missing 'dozenal_feet'; supply a base-12 feet value such as '5;Ɛ'",
                    )
                })?;
                let res = dozenal_feet_to_feet_inches(doz, &options)
                    .map_err(|err| ToolError::new(err.to_string()))?;
                Ok(Structured(Output {
                    unit_conversion: None,
                    feet_inches: Some(res),
                }))
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use mcpref_core::Caller;

    use super::*;

    async fn call(input: Input) -> Result<Structured<Output>, ToolError> {
        let context = CallContext::detached(1, Caller::claimed("test"));
        Tool.run(input, context).await
    }

    #[tokio::test]
    async fn converts_carpentry_and_tgm_units() {
        let Structured(carp) = call(Tool::sample()).await.unwrap();
        assert_eq!(carp.feet_inches.unwrap().dozenal_feet, "5;Ɛ");

        let Structured(back) = call(Input {
            mode: ConversionMode::DozenalToFeetInches,
            dozenal_feet: Some("5;ᘔ6".to_owned()),
            feet: None,
            inches: None,
            ..Tool::sample()
        })
        .await
        .unwrap();
        assert_eq!(back.feet_inches.unwrap().inches_decimal, "10.5");

        let Structured(unit) = call(Input {
            mode: ConversionMode::Unit,
            value: Some(1.0),
            from_unit: Some("in".to_owned()),
            to_unit: Some("pt".to_owned()),
            feet: None,
            inches: None,
            ..Tool::sample()
        })
        .await
        .unwrap();
        assert_eq!(unit.unit_conversion.unwrap().dozenal_value, "60");
    }

    #[tokio::test]
    async fn rejects_missing_required_fields() {
        let mut reg = Registry::new();
        register(&mut reg);
        assert_eq!(reg.len(), 1);

        assert!(
            call(Input {
                precision: 99,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                mode: ConversionMode::Unit,
                value: None,
                from_unit: None,
                to_unit: None,
                feet: None,
                inches: None,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                mode: ConversionMode::Unit,
                value: Some(1.0),
                from_unit: None,
                to_unit: None,
                feet: None,
                inches: None,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                mode: ConversionMode::Unit,
                value: Some(1.0),
                from_unit: Some("m".to_owned()),
                to_unit: None,
                feet: None,
                inches: None,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                mode: ConversionMode::FeetInchesToDozenal,
                feet: None,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                mode: ConversionMode::DozenalToFeetInches,
                dozenal_feet: None,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
    }
}
