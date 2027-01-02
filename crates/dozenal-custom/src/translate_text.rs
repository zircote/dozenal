//! The tool `dozenal_translate_text`.

use dozenal_core::{
    BlobOptions, BlobTranslation, Dialect, FormMode, FormatOptions, LexicalStyle, PercentageMode,
    translate_blob,
};
use mcpref_core::CallContext;
use mcpref_tools::{ReadTool, Registry, Structured, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Maximum input text size in bytes for a single translation call.
const MAX_TEXT_BYTES: usize = 16_384;

/// Adds the tool to the server.
pub fn register(registry: &mut Registry) {
    registry.read(Tool);
}

struct Tool;

/// Arguments for translating written number words and whole string blobs into duodecimal.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    /// Text or string blob containing base-10 numerals and/or English number words.
    text: String,
    /// Transdecimal glyph dialect (`syllabics` = `ᘔ`/`Ɛ`, `pitman` = `↊`/`↋`, `dsa-ascii` = `X`/`E`, `forte` = `T`/`E`, `hex` = `A`/`B`).
    #[serde(default)]
    dialect: Dialect,
    /// Spoken/written nomenclature style for number words (`colloquial`, `pendlebury`, `dsa`, `sdn`).
    #[serde(default)]
    lexical_style: LexicalStyle,
    /// Output form mode (`preserve-form`, `to-digits`, or `to-words`).
    #[serde(default)]
    form_mode: FormMode,
    /// Percentage conversion mode (`numeral-only` or `perbiqua`).
    #[serde(default)]
    percentage_mode: PercentageMode,
    /// Fractional digit precision for non-terminating values (defaults to `8`, max `32`).
    #[serde(default = "default_precision")]
    precision: usize,
    /// Emit exact `(cycle)` notation for repeating fractions instead of rounded digits.
    #[serde(default)]
    exact_repetend: bool,
    /// Leave URLs, emails, code spans, hex colors, semver strings, and `IPv4` addresses untouched.
    #[serde(default = "default_true")]
    protect_technical_spans: bool,
    /// Include the per-span audit diff array (`spans`) in the response (defaults to `true`; set to `false` for dense blobs to stay under the output size limit).
    #[serde(default = "default_true")]
    include_spans: bool,
}

const fn default_precision() -> usize {
    8
}

const fn default_true() -> bool {
    true
}

impl ReadTool for Tool {
    const NAME: &'static str = "dozenal_translate_text";
    const DESCRIPTION: &'static str = "Translates English number words (such as 'thirty-five' to \
        'twenty-elv' and 'forty-seven' to 'thirty-elv') and whole string blobs containing base-10 \
        numerals, ordinals, fractions, and percentages into duodecimal (default ᘔ/Ɛ) while \
        preserving casing, form, and protected technical spans (URLs, code, semver, hex colors).";
    const OPEN_WORLD: bool = false;
    type Input = Input;
    type Output = Structured<BlobTranslation>;

    fn sample() -> Input {
        Input {
            text: "She ordered 35 apples and forty-seven pears.".to_owned(),
            dialect: Dialect::Syllabics,
            lexical_style: LexicalStyle::Colloquial,
            form_mode: FormMode::PreserveForm,
            percentage_mode: PercentageMode::NumeralOnly,
            precision: 8,
            exact_repetend: false,
            protect_technical_spans: true,
            include_spans: true,
        }
    }

    async fn run(
        &self,
        input: Input,
        _: CallContext,
    ) -> Result<Structured<BlobTranslation>, ToolError> {
        if input.text.trim().is_empty() {
            return Err(ToolError::new(
                "the text is empty; provide a number phrase or string blob to translate",
            ));
        }
        if input.text.len() > MAX_TEXT_BYTES {
            return Err(ToolError::new(
                "the text exceeds the 16 KiB limit; split it into smaller chunks",
            ));
        }
        if input.precision > 32 {
            return Err(ToolError::new(
                "precision must be at most 32; choose a value in 0..=32",
            ));
        }

        let options = BlobOptions {
            format: FormatOptions {
                dialect: input.dialect,
                precision: input.precision,
                ..FormatOptions::default()
            },
            lexical_style: input.lexical_style,
            form_mode: input.form_mode,
            percentage_mode: input.percentage_mode,
            exact_repetend: input.exact_repetend,
            protect_technical_spans: input.protect_technical_spans,
        };
        let mut result = translate_blob(&input.text, &options);
        if !input.include_spans {
            result.spans.clear();
        }
        Ok(Structured(result))
    }
}

#[cfg(test)]
mod tests {
    use mcpref_core::Caller;

    use super::*;

    async fn call(input: Input) -> Result<Structured<BlobTranslation>, ToolError> {
        let context = CallContext::detached(1, Caller::claimed("test"));
        Tool.run(input, context).await
    }

    #[tokio::test]
    async fn translates_words_and_blobs() {
        let Structured(res) = call(Tool::sample()).await.unwrap();
        assert_eq!(
            res.translated,
            "She ordered 2Ɛ apples and thirty-elv pears."
        );
        assert_eq!(res.spans.len(), 2);

        let Structured(compact) = call(Input {
            include_spans: false,
            ..Tool::sample()
        })
        .await
        .unwrap();
        assert_eq!(compact.translated, res.translated);
        assert!(compact.spans.is_empty());
    }

    #[tokio::test]
    async fn rejects_empty_and_oversized_text() {
        let mut reg = Registry::new();
        register(&mut reg);
        assert_eq!(reg.len(), 1);

        assert!(
            call(Input {
                text: "   ".to_owned(),
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                text: "a".repeat(MAX_TEXT_BYTES + 1),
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
    }
}
