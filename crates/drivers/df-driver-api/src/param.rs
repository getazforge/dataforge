/// A value bound to a placeholder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Param {
    /// Text the server parses as its placeholder's type.
    Text(String),
    /// Bytes taken as they are, for a binary column.
    Bytes(Vec<u8>),
}
