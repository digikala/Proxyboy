//! Pure logic ported from src/lib and src/features, shared by the window and the terminal
//! UI. One module per TypeScript file; each starts with a doc comment naming its source.
//! Tests sit beside the code. No gpui here.
pub mod command;
pub mod diff_parts;
pub mod drafts;
pub mod expose_parts;
pub mod filters;
pub mod format;
pub mod http_message;
pub mod json_diff;
pub mod json_locate;
pub mod menu;
pub mod mock_text;
pub mod mock_traffic;
pub mod networks;
pub mod pairing;
pub mod pins;
pub mod platform;
pub mod redirect_parts;
pub mod script_completion;
pub mod store_parts;
pub mod suggest;
pub mod theme;
pub mod tools;
pub mod trace_addresses;
pub mod trace_copy;
