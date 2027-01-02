//! The tool `dozenal_calculate`.

use dozenal_core::{ConversionResult, Dialect, FormatOptions, RoundingMode, evaluate_dozenal};
use mcpref_core::CallContext;
use mcpref_tools::{ReadTool, Registry, Structured, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Adds the tool to the server.
pub fn register(registry: &mut Registry) {
    registry.read(Tool);
}

struct Tool;

/// Arguments for evaluating an exact base-12 arithmetic expression.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    /// Base-12 arithmetic expression supporting `+`, `-`, `*`, `/`, `^`, parentheses, `;`, and any base-12 digits (e.g., `"2Ɛ + 1"`, `"(1 / 3) + (1 / 6)"`, `"ᘔ * Ɛ"`).
    expression: String,
    /// Transdecimal glyph dialect for the output (`syllabics` = `ᘔ`/`Ɛ`, `pitman`, `dsa-ascii`, `forte`, `hex`).
    #[serde(default)]
    dialect: Dialect,
    /// Maximum fractional digits for rounded output (defaults to `8`, max `64`).
    #[serde(default = "default_precision")]
    precision: usize,
    /// Rounding mode (`half-even`, `half-up`, `truncate`).
    #[serde(default)]
    rounding: RoundingMode,
}

const fn default_precision() -> usize {
    8
}

impl ReadTool for Tool {
    const NAME: &'static str = "dozenal_calculate";
    const DESCRIPTION: &'static str = "Evaluates an exact rational base-12 (duodecimal) arithmetic \
        expression with +, -, *, /, ^, parentheses, and Humphrey points (;), returning exact \
        dozenal, rounded dozenal, and decimal results.";
    const OPEN_WORLD: bool = false;
    type Input = Input;
    type Output = Structured<ConversionResult>;

    fn sample() -> Input {
        Input {
            expression: "2Ɛ + 1".to_owned(),
            dialect: Dialect::Syllabics,
            precision: 8,
            rounding: RoundingMode::HalfEven,
        }
    }

    async fn run(
        &self,
        input: Input,
        _: CallContext,
    ) -> Result<Structured<ConversionResult>, ToolError> {
        if input.precision > 64 {
            return Err(ToolError::new(
                "precision must be at most 64; choose a value in 0..=64",
            ));
        }
        let options = FormatOptions {
            dialect: input.dialect,
            precision: input.precision,
            rounding: input.rounding,
            ..FormatOptions::default()
        };
        let result = evaluate_dozenal(&input.expression, &options).map_err(|err| {
            ToolError::new(format!(
                "{err}; check base-12 digits and operators (+, -, *, /, ^)"
            ))
        })?;
        Ok(Structured(result))
    }
}

#[cfg(test)]
mod tests {
    use mcpref_core::Caller;

    use super::*;

    async fn call(input: Input) -> Result<Structured<ConversionResult>, ToolError> {
        let context = CallContext::detached(1, Caller::claimed("test"));
        Tool.run(input, context).await
    }

    #[tokio::test]
    async fn evaluates_base12_expressions() {
        let Structured(res) = call(Tool::sample()).await.unwrap();
        assert_eq!(res.exact, "30");
        assert_eq!(res.decimal, "36");
    }

    #[tokio::test]
    async fn rejects_division_by_zero_and_bad_precision() {
        let mut reg = Registry::new();
        register(&mut reg);
        assert_eq!(reg.len(), 1);

        assert!(
            call(Input {
                expression: "10 / 0".to_owned(),
                ..Tool::sample()
            })
            .await
            .is_err()
        );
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
                expression: "((2^1228)^1228)".to_owned(),
                ..Tool::sample()
            })
            .await
            .is_err()
        );
    }
}
