/// Trusted claims decoded from a compact HS256 token.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub(crate) struct Claims {
    pub(crate) sub: String,
    pub(crate) org: String,
    #[serde(default)]
    pub(crate) permissions: Vec<String>,
    pub(crate) exp: usize,
}
