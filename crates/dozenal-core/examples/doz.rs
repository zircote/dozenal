//! Command-line utility demonstrating `dozenal-core` conversions from arguments or stdin.
//!
//! Examples:
//! ```bash
//! cargo run -p dozenal-core --example doz -- "thirty-five and 47"
//! echo "She bought 35 apples and forty-seven pears." | cargo run -p dozenal-core --example doz
//! cargo run -p dozenal-core --example doz -- --num 19.95
//! cargo run -p dozenal-core --example doz -- --calc "(2Ɛ + 1) * (1/3 + 1/6)"
//! ```

use std::env;
use std::io::{self, Read, Write};
use std::process::ExitCode;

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
            positional: Vec::new(),
        }
    }
}

const HELP: &str = "\
doz — duodecimal (base-12) converter powered by dozenal-core (default dialect: ᘔ/Ɛ)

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
  -h, --help            Show this help message
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "error: {msg}");
            ExitCode::FAILURE
        },
    }
}

fn run() -> Result<(), String> {
    let cli = parse_args(env::args().skip(1))?;
    let mut stdout = io::stdout().lock();
    if cli.show_help {
        stdout
            .write_all(HELP.as_bytes())
            .map_err(|err| err.to_string())?;
        return Ok(());
    }

    let input = read_input(&cli.positional)?;
    let format = FormatOptions {
        dialect: cli.dialect,
        precision: cli.precision,
        ..FormatOptions::default()
    };

    match cli.mode {
        Mode::Text => run_text(&cli, &format, &input, &mut stdout),
        Mode::Number { from_dozenal } => {
            run_number(&cli, &format, &input, from_dozenal, &mut stdout)
        },
        Mode::Calc => run_calc(&cli, &format, &input, &mut stdout),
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

fn read_input(positional: &[String]) -> Result<String, String> {
    if !positional.is_empty() {
        return Ok(positional.join(" "));
    }
    let mut buf = String::new();
    io::stdin()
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
        match arg.as_str() {
            "-h" | "--help" => {
                cli.show_help = true;
                return Ok(cli);
            },
            "-n" | "--num" => {
                cli.mode = Mode::Number {
                    from_dozenal: false,
                }
            },
            "-r" | "--from-dozenal" => cli.mode = Mode::Number { from_dozenal: true },
            "-c" | "--calc" => cli.mode = Mode::Calc,
            "--perbiqua" => cli.percentage_mode = PercentageMode::Perbiqua,
            "--exact" => cli.exact_repetend = true,
            "--json" => cli.output = OutputFormat::Json,
            "-d" | "--dialect" => {
                let val = next_val(&mut iter, "--dialect")?;
                cli.dialect = parse_dialect(&val)?;
            },
            "-s" | "--style" => {
                let val = next_val(&mut iter, "--style")?;
                cli.style = parse_style(&val)?;
            },
            "-f" | "--form" => {
                let val = next_val(&mut iter, "--form")?;
                cli.form_mode = parse_form(&val)?;
            },
            "-p" | "--precision" => {
                let val = next_val(&mut iter, "--precision")?;
                cli.precision = val
                    .parse::<usize>()
                    .map_err(|_| format!("invalid precision '{val}'"))?;
            },
            "--" => {
                cli.positional.extend(iter);
                break;
            },
            other
                if other.starts_with('-')
                    && cli.positional.is_empty()
                    && cli.mode != Mode::Calc =>
            {
                return Err(format!("unknown option '{other}'; try --help"));
            },
            _ => cli.positional.push(arg),
        }
    }
    Ok(cli)
}

fn next_val(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("missing value for {flag}"))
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
