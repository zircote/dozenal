//! The trace that a client's request belongs to.

/// The part of W3C Trace Context that this server reads. It holds only numbers, so a client cannot put text into
/// a trace. The field `tracestate`, which can hold text, is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceParent {
    /// The number of the whole trace.
    pub trace: u128,
    /// The number of the step that sent the request.
    pub span: u64,
}

impl TraceParent {
    /// Reads the value of `traceparent`, or gives `None` if it is not valid.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('-');
        let version = hex(parts.next()?, 2)?;
        let trace = hex(parts.next()?, 32)?;
        let span = u64::try_from(hex(parts.next()?, 16)?).ok()?;
        hex(parts.next()?, 2)?;
        // Later versions may add parts. This one has none.
        let fits = version != 0xff && (version != 0 || parts.next().is_none());
        (fits && trace != 0 && span != 0).then_some(Self { trace, span })
    }
}

/// A number of exactly this many digits, in lower case.
fn hex(text: &str, digits: usize) -> Option<u128> {
    let is_digit = |c: u8| matches!(c, b'0'..=b'9' | b'a'..=b'f');
    let fits = text.len() == digits && text.bytes().all(is_digit);
    fits.then(|| u128::from_str_radix(text, 16).ok())?
}
