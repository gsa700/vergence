//! Filter lists, Protection's input (Protection milestone 1, steps 1 and 2).
//!
//! [`parse`] reads a list in uBlock Origin's and Adblock Plus's syntax (the
//! EasyList family, uBlock's own lists, a person's own filters) or a hosts
//! file into an engine-neutral model: network filters, element hiding, and
//! page-wide exceptions, and scriptlet rules for the scriptlets the engine
//! has ([`scriptlet`]). What the model cannot carry (other scriptlets,
//! redirects, procedural selectors and the like) is counted by kind, never
//! dropped silently, so the settings page can say how much of a list is in
//! effect.
//!
//! [`compile`] turns parsed lists into WebKit's content blockers (its
//! content-extension JSON), so blocking runs inside WebKit with nothing
//! asked of us per request. The model stays the input, so another engine
//! can compile it its own way.
//!
//! Every list comes from the network: the parser is a pure function of the
//! text, a line it cannot read is counted and skipped, and nothing panics.
//!
//! No dependencies (whitepaper §8, "Our own parts").

pub mod compile;
pub mod generic;
mod json;
pub mod parse;
mod pattern;
pub mod rules;
pub mod scriptlet;
pub mod styles;
pub mod table;

pub use compile::{Compiled, compile, compile_except, compile_narrowed};
pub use parse::{
    Cosmetic, Domains, List, Network, PageException, PageKind, Party, Pattern, Types, includes, parse, parse_with,
};
