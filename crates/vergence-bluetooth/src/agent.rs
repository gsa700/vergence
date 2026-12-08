//! The pairing agent: BlueZ's questions while a device is paired, and our answers.
//!
//! BlueZ calls `org.bluez.Agent1` on an object of the program that asked for the pairing. Which
//! call depends on what the two ends can do: confirm that both show the same six digits; show
//! digits (or an older device's PIN) to be typed on the device, a keyboard above all; ask for
//! the device's fixed PIN or passkey; or only ask whether to go ahead. [`question`] reads a
//! call into a [`Prompt`]; [`answer`] sends the person's [`Answer`] back as the reply the call
//! wants.
//!
//! We say we can show and type ([`CAPABILITY`]), so BlueZ may use any of them.
//!
//! Rule: a question is put to the person only for the device they are pairing from this page
//! (lib.rs checks; anything else is refused here), and what a device says of itself is never
//! part of the question's words except through [`crate::clean`].

use vergence_dbus::client::Client;
use vergence_dbus::{Message, Value};

/// Where our agent is on our connection.
pub const PATH: &str = "/org/vergence/bluetooth/agent";
pub const INTERFACE: &str = "org.bluez.Agent1";
/// What we tell BlueZ this agent can do: show a code and take one typed.
pub const CAPABILITY: &str = "KeyboardDisplay";
pub const REJECTED: &str = "org.bluez.Error.Rejected";
pub const CANCELED: &str = "org.bluez.Error.Canceled";

/// A pairing question for the person. Each names its device by path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// Both ends show these six digits: are they the same?
    Confirm { device: String, code: String },
    /// Type these digits on the device, then Enter. `typed`: how many it has had so far.
    TypeOnDevice { device: String, code: String, typed: u16 },
    /// The device's own PIN (an older one: often 0000 or 1234, or in its papers).
    EnterPin { device: String },
    /// The six digits the device shows.
    EnterCode { device: String },
    /// Nothing to compare: go ahead with this device?
    Allow { device: String },
}

impl Prompt {
    pub fn device(&self) -> &str {
        match self {
            Prompt::Confirm { device, .. }
            | Prompt::TypeOnDevice { device, .. }
            | Prompt::EnterPin { device }
            | Prompt::EnterCode { device }
            | Prompt::Allow { device } => device,
        }
    }

    /// The call stays open until the person answers (the others only show something, and are
    /// answered at once).
    pub fn waits(&self) -> bool {
        !matches!(self, Prompt::TypeOnDevice { .. })
    }
}

/// What the person said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// For [`Prompt::EnterPin`]: 1 to 16 characters.
    Pin(String),
    /// For [`Prompt::EnterCode`]: 0 to 999999.
    Code(u32),
}

/// A question that waits: the call to answer, and what was asked.
pub struct Question {
    pub call: Message,
    pub prompt: Prompt,
}

/// What a call to us turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Question(Prompt),
    /// A device (by path) wants to use one of its services here.
    Service(String),
    /// BlueZ withdrew its question, or let the agent go.
    Over,
    /// Not a call this agent knows.
    NotOurs,
}

/// Six digits as both ends show them.
pub fn six(code: u32) -> String {
    format!("{:06}", code % 1_000_000)
}

/// Reads a method call made to us.
pub fn question(m: &Message) -> Asked {
    if m.path.as_deref() != Some(PATH) || m.interface.as_deref() != Some(INTERFACE) {
        return Asked::NotOurs;
    }
    let args = m.args().unwrap_or_default();
    let device = match args.first() {
        Some(Value::Path(p)) => p.clone(),
        _ => String::new(),
    };
    let have_device = !device.is_empty();
    match (m.member.as_deref().unwrap_or_default(), args.get(1), args.get(2)) {
        ("Cancel" | "Release", _, _) => Asked::Over,
        (_, _, _) if !have_device => Asked::NotOurs,
        ("RequestConfirmation", Some(Value::U32(code)), _) => {
            Asked::Question(Prompt::Confirm { device, code: six(*code) })
        }
        ("DisplayPasskey", Some(Value::U32(code)), Some(Value::U16(typed))) => {
            Asked::Question(Prompt::TypeOnDevice { device, code: six(*code), typed: *typed })
        }
        ("DisplayPinCode", Some(Value::Str(pin)), _) => {
            Asked::Question(Prompt::TypeOnDevice { device, code: crate::clean(pin), typed: 0 })
        }
        ("RequestPinCode", None, _) => Asked::Question(Prompt::EnterPin { device }),
        ("RequestPasskey", None, _) => Asked::Question(Prompt::EnterCode { device }),
        ("RequestAuthorization", None, _) => Asked::Question(Prompt::Allow { device }),
        ("AuthorizeService", Some(Value::Str(_)), _) => Asked::Service(device),
        _ => Asked::NotOurs,
    }
}

/// The reply a question wants for an answer: Ok(what to return), or Err(the error's name).
/// An answer that does not fit the question (a PIN where yes or no was asked) is a refusal.
pub fn reply_for(prompt: &Prompt, answer: &Answer) -> Result<Vec<Value>, &'static str> {
    match (prompt, answer) {
        (_, Answer::No) => Err(REJECTED),
        (Prompt::Confirm { .. } | Prompt::Allow { .. } | Prompt::TypeOnDevice { .. }, Answer::Yes) => Ok(Vec::new()),
        (Prompt::EnterPin { .. }, Answer::Pin(pin)) if (1..=16).contains(&pin.chars().count()) && pin.is_ascii() => {
            Ok(vec![Value::Str(pin.clone())])
        }
        (Prompt::EnterCode { .. }, Answer::Code(code)) if *code <= 999_999 => Ok(vec![Value::U32(*code)]),
        _ => Err(REJECTED),
    }
}

/// Sends the person's answer as the waiting call's reply.
pub fn answer(c: &mut Client, q: &Question, answer: &Answer) -> std::io::Result<()> {
    match reply_for(&q.prompt, answer) {
        Ok(args) => c.reply(&q.call, &args),
        Err(name) => c.reply_error(&q.call, name, "refused at this computer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "/org/bluez/hci0/dev_AA_BB";

    fn call(member: &str, args: &[Value]) -> Message {
        wired(Message::method_call(":1.99", PATH, INTERFACE, member, args))
    }

    /// As it arrives: numbered and through the wire, so the body is read back from bytes.
    fn wired(mut m: Message) -> Message {
        m.serial = 7;
        Message::parse(&m.serialize()).unwrap()
    }

    fn dev() -> Value {
        Value::Path(DEV.into())
    }

    #[test]
    fn the_questions_bluez_asks() {
        let d = DEV.to_string();
        assert_eq!(
            question(&call("RequestConfirmation", &[dev(), Value::U32(4821)])),
            Asked::Question(Prompt::Confirm { device: d.clone(), code: "004821".into() })
        );
        assert_eq!(
            question(&call("DisplayPasskey", &[dev(), Value::U32(123456), Value::U16(2)])),
            Asked::Question(Prompt::TypeOnDevice { device: d.clone(), code: "123456".into(), typed: 2 })
        );
        assert_eq!(
            question(&call("DisplayPinCode", &[dev(), Value::Str("0000\u{7}".into())])),
            Asked::Question(Prompt::TypeOnDevice { device: d.clone(), code: "0000".into(), typed: 0 })
        );
        assert_eq!(
            question(&call("RequestPinCode", &[dev()])),
            Asked::Question(Prompt::EnterPin { device: d.clone() })
        );
        assert_eq!(
            question(&call("RequestPasskey", &[dev()])),
            Asked::Question(Prompt::EnterCode { device: d.clone() })
        );
        assert_eq!(
            question(&call("RequestAuthorization", &[dev()])),
            Asked::Question(Prompt::Allow { device: d.clone() })
        );
        assert_eq!(question(&call("AuthorizeService", &[dev(), Value::Str("1124".into())])), Asked::Service(d));
        assert_eq!(question(&call("Cancel", &[])), Asked::Over);
        assert_eq!(question(&call("Release", &[])), Asked::Over);
    }

    #[test]
    fn what_is_not_a_question_of_ours() {
        // A method the agent does not have; arguments of the wrong kind; no device; another object.
        assert_eq!(question(&call("Reboot", &[dev()])), Asked::NotOurs);
        assert_eq!(question(&call("RequestConfirmation", &[dev(), Value::Str("1".into())])), Asked::NotOurs);
        assert_eq!(question(&call("RequestPinCode", &[])), Asked::NotOurs);
        assert_eq!(question(&call("RequestPinCode", &[Value::Str(DEV.into())])), Asked::NotOurs);
        let elsewhere = Message::method_call(":1.99", "/org/other", INTERFACE, "RequestPinCode", &[dev()]);
        assert_eq!(question(&wired(elsewhere)), Asked::NotOurs);
        let other = Message::method_call(":1.99", PATH, "org.freedesktop.DBus.Introspectable", "Introspect", &[]);
        assert_eq!(question(&wired(other)), Asked::NotOurs);
    }

    #[test]
    fn answers_fit_their_questions_or_refuse() {
        let d = DEV.to_string();
        let confirm = Prompt::Confirm { device: d.clone(), code: "004821".into() };
        let pin = Prompt::EnterPin { device: d.clone() };
        let code = Prompt::EnterCode { device: d.clone() };
        assert_eq!(reply_for(&confirm, &Answer::Yes), Ok(vec![]));
        assert_eq!(reply_for(&confirm, &Answer::No), Err(REJECTED));
        assert_eq!(reply_for(&Prompt::Allow { device: d }, &Answer::Yes), Ok(vec![]));
        assert_eq!(reply_for(&pin, &Answer::Pin("0000".into())), Ok(vec![Value::Str("0000".into())]));
        assert_eq!(reply_for(&code, &Answer::Code(4821)), Ok(vec![Value::U32(4821)]));
        // Not what was asked, or not a PIN or code at all.
        assert_eq!(reply_for(&confirm, &Answer::Pin("0000".into())), Err(REJECTED));
        assert_eq!(reply_for(&pin, &Answer::Yes), Err(REJECTED));
        assert_eq!(reply_for(&pin, &Answer::Pin(String::new())), Err(REJECTED));
        assert_eq!(reply_for(&pin, &Answer::Pin("1".repeat(17))), Err(REJECTED));
        assert_eq!(reply_for(&code, &Answer::Code(1_000_000)), Err(REJECTED));
        assert_eq!(six(7), "000007");
        assert!(
            confirm.waits() && !Prompt::TypeOnDevice { device: String::new(), code: String::new(), typed: 0 }.waits()
        );
    }
}
