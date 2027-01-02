//! Standalone command-line interface (`doz`) powered by [`dozenal_core`].

use std::fmt;
use std::io::{Read, Write};

use clap::{Parser, ValueEnum};
use dozenal_core::{
    BlobOptions, Dialect, FormMode, FormatOptions, LexicalStyle, NumberForm, PercentageMode,
    evaluate_dozenal, format_dozenal_result, format_dozenal_words, parse_decimal, parse_dozenal,
    translate_blob,
};
use serde::Serialize;

/// Output rendering format for `doz`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable plain text output.
    #[default]
    Pretty,
    /// Structured JSON output.
    Json,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliDialect {
    #[default]
    Syllabics,
    Pitman,
    #[value(name = "dsa-ascii")]
    DsaAscii,
    Forte,
    Hex,
}

impl From<CliDialect> for Dialect {
    fn from(value: CliDialect) -> Self {
        match value {
            CliDialect::Syllabics => Self::Syllabics,
            CliDialect::Pitman => Self::Pitman,
            CliDialect::DsaAscii => Self::DsaAscii,
            CliDialect::Forte => Self::Forte,
            CliDialect::Hex => Self::Hex,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliStyle {
    #[default]
    Colloquial,
    Pendlebury,
    Dsa,
    Sdn,
}

impl From<CliStyle> for LexicalStyle {
    fn from(value: CliStyle) -> Self {
        match value {
            CliStyle::Colloquial => Self::Colloquial,
            CliStyle::Pendlebury => Self::Pendlebury,
            CliStyle::Dsa => Self::Dsa,
            CliStyle::Sdn => Self::Sdn,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliForm {
    #[default]
    Preserve,
    Digits,
    Words,
}

impl From<CliForm> for FormMode {
    fn from(value: CliForm) -> Self {
        match value {
            CliForm::Preserve => Self::PreserveForm,
            CliForm::Digits => Self::ToDigits,
            CliForm::Words => Self::ToWords,
        }
    }
}

#[derive(Debug, clap::Args)]
struct ModeFlags {
    /// Convert a single base-10 number/fraction with full details.
    #[arg(short = 'n', long = "num", conflicts_with_all = ["from_dozenal", "calc"])]
    num: bool,

    /// Convert a single base-12 number/fraction back to base 10.
    #[arg(short = 'r', long = "from-dozenal", conflicts_with_all = ["num", "calc"])]
    from_dozenal: bool,

    /// Evaluate an exact base-12 arithmetic expression.
    #[arg(short = 'c', long = "calc", conflicts_with_all = ["num", "from_dozenal"])]
    calc: bool,
}

#[derive(Debug, clap::Args)]
struct RenderFlags {
    /// Convert `%` into dozenal perbiqua (parts per `100₁₂ = 144`).
    #[arg(long = "perbiqua")]
    perbiqua: bool,

    /// Emit exact `(cycle)` repetends in blob output.
    #[arg(long = "exact")]
    exact: bool,

    /// Shorthand for `--format json`.
    #[arg(long = "json")]
    json: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "doz",
    version,
    about = "Duodecimal (base-12) converter powered by dozenal-core (default dialect: ᘔ/Ɛ)",
    allow_negative_numbers = true
)]
struct Cli {
    #[command(flatten)]
    mode: ModeFlags,

    /// Transdecimal glyph dialect (`syllabics` = ᘔ/Ɛ, `pitman` = ↊/↋, `dsa-ascii` = X/E, `forte` = T/E, `hex` = A/B).
    #[arg(short = 'd', long = "dialect", value_enum, default_value_t = CliDialect::Syllabics)]
    dialect: CliDialect,

    /// Spoken/written nomenclature style.
    #[arg(short = 's', long = "style", value_enum, default_value_t = CliStyle::Colloquial)]
    style: CliStyle,

    /// Output form mode for blob translation.
    #[arg(short = 'f', long = "form", value_enum, default_value_t = CliForm::Preserve)]
    form: CliForm,

    /// Maximum fractional digits for rounded output.
    #[arg(short = 'p', long = "precision", default_value_t = 8)]
    precision: usize,

    /// Output format (`pretty` or `json`).
    #[arg(long = "format", value_enum, default_value_t = OutputFormat::Pretty)]
    format: OutputFormat,

    #[command(flatten)]
    render: RenderFlags,

    /// Text, number, or expression to convert (reads from stdin when omitted).
    #[arg(value_name = "TEXT")]
    positional: Vec<String>,
}

/// Suggested action attached to a [`CliProblem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuggestedFix {
    /// Actionable guidance for resolving the problem.
    pub description: &'static str,
    /// Confidence level of the suggested fix.
    pub applicability: &'static str,
}

/// RFC 9457 problem details emitted by `doz` when a command stops with an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CliProblem {
    /// Stable problem type URI pointing to the reference section.
    #[serde(rename = "type")]
    pub kind: String,
    /// Stable human-readable title for this problem type.
    pub title: &'static str,
    /// Closest HTTP status code.
    pub status: u16,
    /// Occurrence-specific detail message.
    pub detail: String,
    /// Process exit code (`2` usage, `4` input, `70` internal).
    pub exit_code: u8,
    /// Retry delay in seconds, always `None` for deterministic CLI errors.
    pub retry_after: Option<u64>,
    /// Suggested fix for the user or agent.
    pub suggested_fix: SuggestedFix,
    /// Automated code actions (always empty).
    pub code_actions: Vec<serde_json::Value>,
}

impl CliProblem {
    fn new(
        slug: &'static str,
        title: &'static str,
        status: u16,
        exit_code: u8,
        detail: String,
        fix: &'static str,
    ) -> Self {
        let repo = env!("CARGO_PKG_REPOSITORY");
        let page = format!("docs/reference/dozenal-api-and-tools.md#{slug}");
        let kind = if repo.is_empty() {
            page
        } else {
            format!("{repo}/blob/main/{page}")
        };
        Self {
            kind,
            title,
            status,
            detail,
            exit_code,
            retry_after: None,
            suggested_fix: SuggestedFix {
                description: fix,
                applicability: "maybe_incorrect",
            },
            code_actions: Vec::new(),
        }
    }

    fn usage(detail: String) -> Box<Self> {
        Box::new(Self::new(
            "usage-invalid",
            "The command line has a mistake",
            400,
            2,
            detail,
            "correct the option or value; run `doz --help` to list valid options",
        ))
    }

    fn input(detail: String, fix: &'static str) -> Box<Self> {
        Box::new(Self::new(
            "input-invalid",
            "Input is not valid",
            400,
            4,
            detail,
            fix,
        ))
    }

    fn internal(detail: String) -> Box<Self> {
        Box::new(Self::new(
            "internal-error",
            "Output could not be written",
            500,
            70,
            detail,
            "check stdout/stdin availability and retry",
        ))
    }
}

impl fmt::Display for CliProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Error: {}\n  Fix: {}",
            self.detail, self.suggested_fix.description
        )
    }
}

/// Runs the `doz` CLI with the given arguments (excluding argv\[0\]), input stream, and output stream.
pub fn run(
    args: impl IntoIterator<Item = String>,
    stdin: &mut impl Read,
    stdout: &mut impl Write,
) -> Result<(), Box<CliProblem>> {
    let raw_args = std::iter::once("doz".to_owned()).chain(args);
    let cli = match Cli::try_parse_from(raw_args) {
        Ok(parsed) => parsed,
        Err(err) => {
            if matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                return stdout
                    .write_all(err.to_string().as_bytes())
                    .map_err(|io_err| CliProblem::internal(io_err.to_string()));
            }
            return Err(CliProblem::usage(clean_clap_message(&err)));
        },
    };

    let input = read_input(&cli.positional, stdin)?;
    let output_format = if cli.render.json {
        OutputFormat::Json
    } else {
        cli.format
    };
    let format = FormatOptions {
        dialect: cli.dialect.into(),
        precision: cli.precision,
        ..FormatOptions::default()
    };

    if cli.mode.calc {
        run_calc(output_format, &format, &input, stdout)
    } else if cli.mode.num || cli.mode.from_dozenal {
        run_number(
            output_format,
            cli.style.into(),
            &format,
            &input,
            cli.mode.from_dozenal,
            stdout,
        )
    } else {
        run_text(&cli, output_format, &format, &input, stdout)
    }
}

fn clean_clap_message(error: &clap::Error) -> String {
    let text = error.render().to_string();
    let text = text.split("\n\nUsage:").next().unwrap_or_default();
    let text = text
        .split("\n\nFor more information")
        .next()
        .unwrap_or_default();
    let text = text.strip_prefix("error:").unwrap_or(text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn run_text(
    cli: &Cli,
    output: OutputFormat,
    format: &FormatOptions,
    input: &str,
    out: &mut impl Write,
) -> Result<(), Box<CliProblem>> {
    let options = BlobOptions {
        format: format.clone(),
        lexical_style: cli.style.into(),
        form_mode: cli.form.into(),
        percentage_mode: if cli.render.perbiqua {
            PercentageMode::Perbiqua
        } else {
            PercentageMode::NumeralOnly
        },
        exact_repetend: cli.render.exact,
        protect_technical_spans: true,
    };
    let result = translate_blob(input, &options);
    if output == OutputFormat::Json {
        let json = serde_json::to_string_pretty(&result)
            .map_err(|err| CliProblem::internal(err.to_string()))?;
        writeln!(out, "{json}").map_err(|err| CliProblem::internal(err.to_string()))
    } else {
        writeln!(out, "{}", result.translated).map_err(|err| CliProblem::internal(err.to_string()))
    }
}

fn run_number(
    output: OutputFormat,
    style: LexicalStyle,
    format: &FormatOptions,
    input: &str,
    from_dozenal: bool,
    out: &mut impl Write,
) -> Result<(), Box<CliProblem>> {
    let rational = if from_dozenal {
        parse_dozenal(input).map_err(|err| {
            CliProblem::input(
                err.to_string(),
                "pass a valid base-12 number such as '2Ɛ' or '0;4'",
            )
        })?
    } else {
        parse_decimal(input).map_err(|err| {
            CliProblem::input(
                err.to_string(),
                "pass a valid base-10 number such as '35', '19.95', or '1/3'",
            )
        })?
    };
    let conv = format_dozenal_result(&rational, format);
    let words = format_dozenal_words(&rational, style, NumberForm::Cardinal, format.precision);
    if output == OutputFormat::Json {
        let payload = serde_json::json!({ "conversion": conv, "words": words });
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|err| CliProblem::internal(err.to_string()))?;
        return writeln!(out, "{json}").map_err(|err| CliProblem::internal(err.to_string()));
    }
    writeln!(out, "dozenal:  {}", conv.exact)
        .map_err(|err| CliProblem::internal(err.to_string()))?;
    if conv.rounded != conv.exact {
        writeln!(out, "rounded:  {}", conv.rounded)
            .map_err(|err| CliProblem::internal(err.to_string()))?;
    }
    writeln!(out, "decimal:  {}", conv.decimal)
        .map_err(|err| CliProblem::internal(err.to_string()))?;
    writeln!(out, "rational: {}/{}", conv.numerator, conv.denominator)
        .map_err(|err| CliProblem::internal(err.to_string()))?;
    writeln!(out, "words:    {words}").map_err(|err| CliProblem::internal(err.to_string()))
}

fn run_calc(
    output: OutputFormat,
    format: &FormatOptions,
    input: &str,
    out: &mut impl Write,
) -> Result<(), Box<CliProblem>> {
    let conv = evaluate_dozenal(input, format).map_err(|err| {
        CliProblem::input(
            err.to_string(),
            "check base-12 digits and operators (+, -, *, /, ^)",
        )
    })?;
    if output == OutputFormat::Json {
        let json = serde_json::to_string_pretty(&conv)
            .map_err(|err| CliProblem::internal(err.to_string()))?;
        return writeln!(out, "{json}").map_err(|err| CliProblem::internal(err.to_string()));
    }
    writeln!(out, "{} (decimal: {})", conv.exact, conv.decimal)
        .map_err(|err| CliProblem::internal(err.to_string()))
}

fn read_input(positional: &[String], stdin: &mut impl Read) -> Result<String, Box<CliProblem>> {
    if !positional.is_empty() {
        return Ok(positional.join(" "));
    }
    let mut buf = String::new();
    stdin
        .read_to_string(&mut buf)
        .map_err(|err| CliProblem::internal(err.to_string()))?;
    let trimmed = buf.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Err(CliProblem::input(
            "no input provided".to_owned(),
            "pass text as arguments or pipe input via stdin (run `doz --help` for examples)",
        ));
    }
    Ok(trimmed.to_owned())
}
