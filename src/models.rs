// Public types returned to consumers of this crate.
// Re-exported at the crate root via `pub use models::*`.
//
// Most request/response structs are generated at build time by `build.rs` from
// `oas.json` and `models.json` into `$OUT_DIR/models.rs`. Only generic wrappers
// and non-schema query parameter structs are maintained by hand below.

use serde::{Deserialize, Serialize};

/// A paginated result set returned by list endpoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    /// Total number of rows across all pages.
    pub total_rows: i64,
    /// Current page number.
    pub current_page: i32,
    /// Number of entries per page.
    pub current_size: i32,
    /// Items on this page.
    pub data: Vec<T>,
}

/// Type of a group profile.
///
/// `0`: IP Group; `1`: IP Port Group; `2`: MAC Group; `3`: IPv6 Group;
/// `4`: IPv6 Port Group; `5`: Country Group; `7`: Domain Group.
pub type GroupProfileType = i32;

/// Optional query parameters for [`crate::OmadaClient::devices_page`] and
/// [`crate::OmadaClient::devices`].
#[derive(Debug, Clone, Default)]
pub struct DeviceListParams {
    /// Fuzzy search key; supports name, MAC, and IP.
    pub search_key: Option<String>,
    /// Sort by name: `"asc"` or `"desc"`.
    pub sort_name: Option<String>,
    /// Sort by status: `"asc"` or `"desc"`.
    pub sort_status: Option<String>,
    /// Sort by IP: `"asc"` or `"desc"`.
    pub sort_ip: Option<String>,
    /// Filter by tag name.
    pub filter_tag: Option<String>,
}

#[allow(
    clippy::doc_markdown,
    clippy::struct_excessive_bools,
    clippy::struct_field_names,
    deprecated
)]
mod generated {
    #[allow(unused_imports)]
    use std::collections::HashMap;

    use serde::{Deserialize, Serialize};

    include!(concat!(env!("OUT_DIR"), "/models.rs"));
}

pub use generated::*;
