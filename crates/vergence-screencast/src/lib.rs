//! Screen sharing for other programs (recording milestone 1, step 6): a
//! program that shares the screen (a browser in a call, OBS) asks the
//! desktop portal's ScreenCast, and is handed a PipeWire video node to
//! read. The server takes the screen's pictures as it does for a
//! recording and hands them to a helper, `vergence-screencast` (libexec),
//! which publishes them through the system's libpipewire. Nothing of
//! PipeWire is loaded into the server.
//!
//! [`proto`] is what goes between the server and the helper; [`pod`]
//! writes the few SPA "pods" (PipeWire's typed values) the stream needs,
//! which libpipewire builds with C macros rather than functions.

pub mod pod;
pub mod proto;
