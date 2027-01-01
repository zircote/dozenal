//! The tool `dozenal_convert_number`.

use dozenal_core::{
    ConversionResult, Dialect, FormatOptions, LexicalStyle, NumberForm, RoundingMode,
    decimal_to_dozenal, dozenal_to_decimal, format_dozenal_words, parse_decimal, parse_dozenal,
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

/// Source base for `dozenal_convert_number`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
enum SourceBase {
    /// Decimal (base 10) input, converted into duodecimal (base 12).
    #[default]
    Decimal,
    /// Duodecimal (base 12) input, converted into decimal (base 10) and canonical base 12.
    Dozenal,
}

/// Arguments for converting an exact number or fraction between base 10 and base 12.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    /// The number or fraction to convert (e.g., `"35"`, `"19.95"`, `"1/3"`, `"2Ɛ"`, `"0;1(2497)"`).
    value: String,
    /// Base of the input value (`decimal` or `dozenal`; defaults to `decimal`).
    #[serde(default)]
    from_base: SourceBase,
    /// Transdecimal glyph dialect (`syllabics` = `ᘔ`/`Ɛ`, `pitman` = `↊`/`↋`, `dsa-ascii` = `X`/`E`, `forte` = `T`/`E`, `hex` = `A`/`B`).
    #[serde(default)]
    dialect: Dialect,
    /// Spoken/written nomenclature style for the `words` field (`colloquial`, `pendlebury`, `dsa`, `sdn`).
    #[serde(default)]
    lexical_style: LexicalStyle,
    /// Maximum fractional digits for rounded output (defaults to `8`, max `64`).
    #[serde(default = "default_precision")]
    precision: usize,
    /// Rounding mode for rounded output (`half-even`, `half-up`, `truncate`).
    #[serde(default)]
    rounding: RoundingMode,
}

const fn default_precision() -> usize {
    8
}

/// Structured conversion result including exact repetend, rational parts, and verbalization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
struct Output {
    /// Exact and rounded conversion details.
    conversion: ConversionResult,
    /// Spoken/written dozenal words in the requested lexical style.
    words: String,
}

impl ReadTool for Tool {
    const NAME: &'static str = "dozenal_convert_number";
    const DESCRIPTION: &'static str = "Converts an exact base-10 or base-12 integer, decimal, or \
        fraction into duodecimal (defaulting to ᘔ/Ɛ with Humphrey point ;) and decimal, with \
        exact repeating-cycle detection, rational numerator/denominator, divisibility, and \
        spoken dozenal words.";
    const OPEN_WORLD: bool = false;
    type Input = Input;
    type Output = Structured<Output>;

    fn sample() -> Input {
        Input {
            value: "35".to_owned(),
            from_base: SourceBase::Decimal,
            dialect: Dialect::Syllabics,
            lexical_style: LexicalStyle::Colloquial,
            precision: 8,
            rounding: RoundingMode::HalfEven,
        }
    }

    async fn run(&self, input: Input, _: CallContext) -> Result<Structured<Output>, ToolError> {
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
        let (conversion, rational) = match input.from_base {
            SourceBase::Decimal => {
                let conv = decimal_to_dozenal(&input.value, &options)
                    .map_err(|err| ToolError::new(format!("{err}; pass a valid base-10 number")))?;
                let rat = parse_decimal(&input.value)
                    .map_err(|err| ToolError::new(format!("{err}; pass a valid base-10 number")))?;
                (conv, rat)
            },
            SourceBase::Dozenal => {
                let conv = dozenal_to_decimal(&input.value, &options)
                    .map_err(|err| ToolError::new(format!("{err}; pass a valid base-12 number")))?;
                let rat = parse_dozenal(&input.value)
                    .map_err(|err| ToolError::new(format!("{err}; pass a valid base-12 number")))?;
                (conv, rat)
            },
        };
        let words = format_dozenal_words(
            &rational,
            input.lexical_style,
            NumberForm::Cardinal,
            input.precision,
        );
        Ok(Structured(Output { conversion, words }))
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
    async fn converts_decimal_and_dozenal_numbers() {
        let Structured(out) = call(Tool::sample()).await.unwrap();
        assert_eq!(out.conversion.exact, "2Ɛ");
        assert_eq!(out.words, "twenty-elv");

        let Structured(back) = call(Input {
            value: "3Ɛ".to_owned(),
            from_base: SourceBase::Dozenal,
            dialect: Dialect::Syllabics,
            lexical_style: LexicalStyle::Colloquial,
            precision: 8,
            rounding: RoundingMode::HalfEven,
        })
        .await
        .unwrap();
        assert_eq!(back.conversion.decimal, "47");
        assert_eq!(back.words, "thirty-elv");
    }

    #[tokio::test]
    async fn rejects_bad_input_and_excessive_precision() {
        let mut reg = Registry::new();
        register(&mut reg);
        assert_eq!(reg.len(), 1);

        let err = call(Input {
            value: "not-a-number".to_owned(),
            ..Tool::sample()
        })
        .await
        .unwrap_err();
        assert!(err.to_string().contains("invalid"));

        let err = call(Input {
            value: "not-a-dozenal".to_owned(),
            from_base: SourceBase::Dozenal,
            ..Tool::sample()
        })
        .await
        .unwrap_err();
        assert!(err.to_string().contains("invalid"));

        let err = call(Input {
            precision: 100,
            ..Tool::sample()
        })
        .await
        .unwrap_err();
        assert!(err.to_string().contains("precision"));
    }
}
