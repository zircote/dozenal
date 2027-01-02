//! The tool `dozenal_pitch_class`.

use dozenal_core::{Dialect, PitchClassAnalysis, analyze_pitch_classes};
use mcpref_core::CallContext;
use mcpref_tools::{ReadTool, Registry, Structured, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Adds the tool to the server.
pub fn register(registry: &mut Registry) {
    registry.read(Tool);
}

struct Tool;

/// Arguments for analyzing a mod-12 musical pitch-class set.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    /// Pitch classes as integers `0`–`11`, base-12 glyphs (`ᘔ`, `Ɛ`, `T`, `X`), or chromatic note names (`C`, `F#`, `Bb`).
    pitches: Vec<String>,
    /// Transposition interval `T_n` (`0`–`11`; defaults to `0`).
    #[serde(default)]
    transpose: u8,
    /// Inversion index `I_n` (`0`–`11`; defaults to `0`).
    #[serde(default)]
    invert_index: u8,
    /// Output glyph dialect (`syllabics` = `ᘔ`/`Ɛ`, `forte` = `T`/`E`, `pitman`, `dsa-ascii`, `hex`).
    #[serde(default)]
    dialect: Dialect,
}

impl ReadTool for Tool {
    const NAME: &'static str = "dozenal_pitch_class";
    const DESCRIPTION: &'static str = "Analyzes a mod-12 musical pitch-class set (12-TET), \
        rendering glyphs in the requested base-12 dialect (default ᘔ/Ɛ or Forte T/E) and \
        computing transposition T_n, inversion I_n, and the Forte interval-class vector.";
    const OPEN_WORLD: bool = false;
    type Input = Input;
    type Output = Structured<PitchClassAnalysis>;

    fn sample() -> Input {
        Input {
            pitches: vec!["C".to_owned(), "E".to_owned(), "G".to_owned(), "Bb".to_owned()],
            transpose: 2,
            invert_index: 0,
            dialect: Dialect::Syllabics,
        }
    }

    async fn run(
        &self,
        input: Input,
        _: CallContext,
    ) -> Result<Structured<PitchClassAnalysis>, ToolError> {
        if input.pitches.len() > 24 {
            return Err(ToolError::new(
                "at most 24 pitch tokens may be supplied in one call",
            ));
        }
        if input.transpose >= 12 {
            return Err(ToolError::new(
                "transpose must be in 0..=11; choose a pitch-class interval under 12",
            ));
        }
        if input.invert_index >= 12 {
            return Err(ToolError::new(
                "invert_index must be in 0..=11; choose a pitch-class index under 12",
            ));
        }
        let analysis = analyze_pitch_classes(
            &input.pitches,
            input.transpose,
            input.invert_index,
            input.dialect,
        )
        .map_err(|err| ToolError::new(err.to_string()))?;
        Ok(Structured(analysis))
    }
}

#[cfg(test)]
mod tests {
    use mcpref_core::Caller;

    use super::*;

    async fn call(input: Input) -> Result<Structured<PitchClassAnalysis>, ToolError> {
        let context = CallContext::detached(1, Caller::claimed("test"));
        Tool.run(input, context).await
    }

    #[tokio::test]
    async fn analyzes_dominant_seventh_chord() {
        let Structured(res) = call(Tool::sample()).await.unwrap();
        assert_eq!(res.glyphs, vec!["0", "4", "7", "ᘔ"]);
        assert_eq!(res.interval_class_vector, [0, 1, 2, 1, 1, 1]);
    }

    #[tokio::test]
    async fn rejects_empty_and_invalid_pitch_sets() {
        let mut reg = Registry::new();
        register(&mut reg);
        assert_eq!(reg.len(), 1);

        assert!(
            call(Input {
                pitches: Vec::new(),
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                pitches: vec!["C".to_owned(); 25],
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                pitches: vec!["H#".to_owned()],
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                transpose: 12,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
        assert!(
            call(Input {
                invert_index: 12,
                ..Tool::sample()
            })
            .await
            .is_err()
        );
    }
}
