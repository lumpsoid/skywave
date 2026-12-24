//! Text helpers more than one page's wording uses.

use std::fmt::Display;

use skywave_present::text::clean_line;

/// What a page says under an empty field for the server's address.
pub(crate) const ADDRESS_MISSING: &str = "Enter the server's address, e.g. myhost.local:7443.";

/// `error` as a full sentence of its own.
pub(crate) fn sentence(error: &impl Display) -> String {
    format!("{}.", sentence_case(&clean_line(&error.to_string())))
}

/// `text` with its first letter upper case.
pub(crate) fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
