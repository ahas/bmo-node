//! The code a store's refusal carries.

pub fn code(error: store::StoreError) -> &'static str {
  error.refusal().map(|refusal| refusal.code.as_str()).unwrap_or("not a refusal")
}
