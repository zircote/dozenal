//! Standalone command-line interface (`doz`) powered by [`dozenal_core`].

use std::io::{Read, Write};

use dozenal_core::{
    BlobOptions, Dialect, FormMode, FormatOptions, LexicalStyle, NumberForm, PercentageMode,
    decimal_to_dozenal, dozenal_to_decimal, evaluate_dozenal, format_dozenal_words, parse_decimal,
    parse_dozenal, translate_blob,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Text,
    Number { from_dozenal: bool },
    Calc,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Plain,
    Json,
}

struct Cli {
    mode: Mode,
    dialect: Dialect,
    style: LexicalStyle,
    form_mode: FormMode,
    percentage_mode: PercentageMode,
    precision: usize,
    exact_repetend: bool,
    output: OutputFormat,
    show_help: bool,
    show_version: bool,
    positional: Vec<String>,
}

impl Default for Cli {
    fn default() -> Self {
        Self {
            mode: Mode::Text,
            dialect: Dialect::Syllabics,
            style: LexicalStyle::Colloquial,
            form_mode: FormMode::PreserveForm,
            percentage_mode: PercentageMode::NumeralOnly,
            precision: 8,
            exact_repetend: false,
            output: OutputFormat::Plain,
            show_help: false,
            show_version: false,
            positional: Vec::new(),
        }
    }
}

const HELP: &str = "\
doz - duodecimal (base-12) converter powered by dozenal-core (default dialect: ᘔ/Ɛ)

USAGE:
  doz [OPTIONS] [TEXT...]
  echo \"thirty-five and 47\" | doz [OPTIONS]

MODES:
  (default)             Translate text numbers and whole string blobs into base 12
  -n, --num             Convert a single base-10 number/fraction with full details
  -r, --from-dozenal    Convert a single base-12 number/fraction back to base 10
  -c, --calc            Evaluate an exact base-12 arithmetic expression

OPTIONS:
  -d, --dialect <NAME>  syllabics (ᘔ/Ɛ, default), pitman (↊/↋), dsa-ascii (X/E), forte (T/E), hex (A/B)
  -s, --style <NAME>    colloquial (default), pendlebury, dsa, sdn
  -f, --form <MODE>     preserve (default), digits, words
  -p, --precision <N>   Max fractional digits (default: 8)
      --perbiqua        Convert % into dozenal perbiqua (parts per 100₁₂ = 144)
      --exact           Emit exact (cycle) repetends in blob output
      --json            Emit structured JSON output
  -V, --version         Print version
  -h, --help            Show this help message
";

/// Runs the `doz` CLI with the given arguments, input stream, and output stream.
pub fn run(
    args: impl IntoIterator<Item = String>,
    stdin: &mut impl Read,
    stdout: &mut impl Write,
) -> Result<(), String> {
    let cli = parse_args(args)?;
    if cli.show_help {
        return stdout
            .write_all(HELP.as_bytes())
            .map_err(|err| err.to_string());
    }
    if cli.show_version {
        return writeln!(stdout, "doz {}", env!("CARGO_PKG_VERSION"))
            .map_err(|err| err.to_string());
    }

    let input = read_input(&cli.positional, stdin)?;
    let format = FormatOptions {
        dialect: cli.dialect,
        precision: cli.precision,
        ..FormatOptions::default()
    };

    match cli.mode {
        Mode::Text => run_text(&cli, &format, &input, stdout),
        Mode::Number { from_dozenal } => run_number(&cli, &format, &input, from_dozenal, stdout),
        Mode::Calc => run_calc(&cli, &format, &input, stdout),
    }
}

fn run_text(
    cli: &Cli,
    format: &FormatOptions,
    input: &str,
    out: &mut impl Write,
) -> Result<(), String> {
    let options = BlobOptions {
        format: format.clone(),
        lexical_style: cli.style,
        form_mode: cli.form_mode,
        percentage_mode: cli.percentage_mode,
        exact_repetend: cli.exact_repetend,
        protect_technical_spans: true,
    };
    let result = translate_blob(input, &options);
    if cli.output == OutputFormat::Json {
        let json = serde_json::to_string_pretty(&result).map_err(|err| err.to_string())?;
        writeln!(out, "{json}").map_err(|err| err.to_string())
    } else {
        writeln!(out, "{}", result.translated).map_err(|err| err.to_string())
    }
}

fn run_number(
    cli: &Cli,
    format: &FormatOptions,
    input: &str,
    from_dozenal: bool,
    out: &mut impl Write,
) -> Result<(), String> {
    let (conv, rational) = if from_dozenal {
        (
            dozenal_to_decimal(input, format).map_err(|err| err.to_string())?,
            parse_dozenal(input).map_err(|err| err.to_string())?,
        )
    } else {
        (
            decimal_to_dozenal(input, format).map_err(|err| err.to_string())?,
            parse_decimal(input).map_err(|err| err.to_string())?,
        )
    };
    let words = format_dozenal_words(&rational, cli.style, NumberForm::Cardinal, cli.precision);
    if cli.output == OutputFormat::Json {
        let payload = serde_json::json!({ "conversion": conv, "words": words });
        let json = serde_json::to_string_pretty(&payload).map_err(|err| err.to_string())?;
        return writeln!(out, "{json}").map_err(|err| err.to_string());
    }
    writeln!(out, "dozenal:  {}", conv.exact).map_err(|err| err.to_string())?;
    if conv.rounded != conv.exact {
        writeln!(out, "rounded:  {}", conv.rounded).map_err(|err| err.to_string())?;
    }
    writeln!(out, "decimal:  {}", conv.decimal).map_err(|err| err.to_string())?;
    writeln!(out, "rational: {}/{}", conv.numerator, conv.denominator)
        .map_err(|err| err.to_string())?;
    writeln!(out, "words:    {words}").map_err(|err| err.to_string())
}

fn run_calc(
    cli: &Cli,
    format: &FormatOptions,
    input: &str,
    out: &mut impl Write,
) -> Result<(), String> {
    let conv = evaluate_dozenal(input, format).map_err(|err| err.to_string())?;
    if cli.output == OutputFormat::Json {
        let json = serde_json::to_string_pretty(&conv).map_err(|err| err.to_string())?;
        return writeln!(out, "{json}").map_err(|err| err.to_string());
    }
    writeln!(out, "{} (decimal: {})", conv.exact, conv.decimal).map_err(|err| err.to_string())
}

fn read_input(positional: &[String], stdin: &mut impl Read) -> Result<String, String> {
    if !positional.is_empty() {
        return Ok(positional.join(" "));
    }
    let mut buf = String::new();
    stdin
        .read_to_string(&mut buf)
        .map_err(|err| err.to_string())?;
    let trimmed = buf.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Err(
            "no input provided; pass text as arguments or pipe via stdin (try --help)".to_owned(),
        );
    }
    Ok(trimmed.to_owned())
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if apply_flag(&mut cli, &arg, &mut iter)? {
            return Ok(cli);
        }
    }
    Ok(cli)
}

fn apply_flag(
    cli: &mut Cli,
    arg: &str,
    iter: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match arg {
        "-h" | "--help" => {
            cli.show_help = true;
            return Ok(true);
        },
        "-V" | "--version" => {
            cli.show_version = true;
            return Ok(true);
        },
        "-n" | "--num" => {
            cli.mode = Mode::Number {
                from_dozenal: false,
            };
        },
        "-r" | "--from-dozenal" => cli.mode = Mode::Number { from_dozenal: true },
        "-c" | "--calc" => cli.mode = Mode::Calc,
        "--perbiqua" => cli.percentage_mode = PercentageMode::Perbiqua,
        "--exact" => cli.exact_repetend = true,
        "--json" => cli.output = OutputFormat::Json,
        "-d" | "--dialect" => cli.dialect = parse_dialect(&next_val(iter, "--dialect")?)?,
        "-s" | "--style" => cli.style = parse_style(&next_val(iter, "--style")?)?,
        "-f" | "--form" => cli.form_mode = parse_form(&next_val(iter, "--form")?)?,
        "-p" | "--precision" => cli.precision = parse_precision(&next_val(iter, "--precision")?)?,
        "--" => {
            cli.positional.extend(iter);
            return Ok(true);
        },
        other if other.starts_with('-') && cli.positional.is_empty() && cli.mode != Mode::Calc => {
            return Err(format!("unknown option '{other}'; try --help"));
        },
        _ => cli.positional.push(arg.to_owned()),
    }
    Ok(false)
}

fn next_val(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_precision(val: &str) -> Result<usize, String> {
    val.parse::<usize>()
        .map_err(|_| format!("invalid precision '{val}'"))
}

fn parse_dialect(val: &str) -> Result<Dialect, String> {
    match val {
        "syllabics" => Ok(Dialect::Syllabics),
        "pitman" => Ok(Dialect::Pitman),
        "dsa-ascii" => Ok(Dialect::DsaAscii),
        "forte" => Ok(Dialect::Forte),
        "hex" => Ok(Dialect::Hex),
        _ => Err(format!("unknown dialect '{val}'")),
    }
}

fn parse_style(val: &str) -> Result<LexicalStyle, String> {
    match val {
        "colloquial" => Ok(LexicalStyle::Colloquial),
        "pendlebury" => Ok(LexicalStyle::Pendlebury),
        "dsa" => Ok(LexicalStyle::Dsa),
        "sdn" => Ok(LexicalStyle::Sdn),
        _ => Err(format!("unknown lexical style '{val}'")),
    }
}

fn parse_form(val: &str) -> Result<FormMode, String> {
    match val {
        "preserve" => Ok(FormMode::PreserveForm),
        "digits" => Ok(FormMode::ToDigits),
        "words" => Ok(FormMode::ToWords),
        _ => Err(format!("unknown form mode '{val}'")),
    }
}
