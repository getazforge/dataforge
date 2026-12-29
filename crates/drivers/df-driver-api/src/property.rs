//! Driver properties: the named settings a connection gives its driver beyond the fields
//! every engine shares.

use std::ops::RangeInclusive;
use std::time::Duration;

use crate::{DriverError, ErrorKind};

/// A property a driver knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub name: &'static str,
    pub description: &'static str,
    pub values: PropertyValues,
}

/// What a property can be set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyValues {
    /// Any text but none at all. Only the server can tell whether it means something.
    Text,
    /// `on` or `off`.
    Toggle,
    Number(RangeInclusive<u32>),
}

impl Property {
    pub const APPLICATION_NAME: Self = Self {
        name: "application_name",
        description: "Name the session gives the server",
        values: PropertyValues::Text,
    };

    pub const CONNECT_TIMEOUT: Self = Self {
        name: "connect_timeout",
        description: "Seconds to wait for the connection",
        values: PropertyValues::Number(1..=3600),
    };
}

/// The parts of a name, in lower case and without separators, that only a setting of the
/// encryption has. How a connection is encrypted and what it verifies is
/// [`SslMode`](crate::SslMode)'s alone: a property could make it weaker than it says.
const ENCRYPTION: [&str; 7] = [
    "ssl",
    "tls",
    "encrypt",
    "certificate",
    "channelbinding",
    "gssenc",
    "insecure",
];

/// The properties of a connection, once its driver has accepted them all.
#[derive(Debug)]
pub struct Properties<'a>(&'a [(String, String)]);

impl<'a> Properties<'a> {
    /// Accepts `given` when a driver that knows `known` can hold to every one.
    pub fn check(known: &[Property], given: &'a [(String, String)]) -> Result<Self, DriverError> {
        match (0..given.len()).find_map(|index| refusal(known, given, index)) {
            Some(refused) => Err(refused),
            None => Ok(Self(given)),
        }
    }

    pub fn text(&self, name: &str) -> Option<&'a str> {
        let (_, value) = self.0.iter().find(|(given, _)| given == name)?;
        Some(value)
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        // `check` refused what does not parse.
        self.text(name)?.parse().ok()
    }

    /// [`Property::CONNECT_TIMEOUT`], or `default` when it is not given.
    pub fn connect_timeout(&self, default: Duration) -> Duration {
        self.number(Property::CONNECT_TIMEOUT.name)
            .map_or(default, |seconds| Duration::from_secs(seconds.into()))
    }
}

/// Why a driver that knows `known` refuses the property at `index` of `given`; `None` when
/// it takes it.
pub fn refusal(
    known: &[Property],
    given: &[(String, String)],
    index: usize,
) -> Option<DriverError> {
    let (name, value) = given.get(index)?;
    let what = if name.is_empty() {
        "a property needs a name".to_owned()
    } else if sets_encryption(name) {
        format!("`{name}` cannot be a property: encryption follows the SSL mode only")
    } else if given[..index].iter().any(|(earlier, _)| earlier == name) {
        format!("property `{name}` is given twice")
    } else if let Some(property) = known.iter().find(|property| property.name == name) {
        let wanted = property.values.unmet_by(value)?;
        format!("property `{name}` takes {wanted}")
    } else {
        format!("the driver does not know the property `{name}`")
    };
    Some(DriverError::new(ErrorKind::Unsupported, what))
}

fn sets_encryption(name: &str) -> bool {
    let plain: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    ENCRYPTION.iter().any(|part| plain.contains(part))
}

impl PropertyValues {
    /// What `value` should have been, when it is not one of these.
    fn unmet_by(&self, value: &str) -> Option<String> {
        match self {
            Self::Text => value.trim().is_empty().then(|| "a value".to_owned()),
            Self::Toggle => (!matches!(value, "on" | "off")).then(|| "`on` or `off`".to_owned()),
            Self::Number(range) => {
                let taken = value.parse().is_ok_and(|number| range.contains(&number));
                (!taken).then(|| format!("a number from {} to {}", range.start(), range.end()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: [Property; 3] = [
        Property::CONNECT_TIMEOUT,
        Property::APPLICATION_NAME,
        Property {
            name: "foreign_keys",
            description: "",
            values: PropertyValues::Toggle,
        },
    ];

    fn refused(given: &[(&str, &str)]) -> Option<String> {
        let given: Vec<_> = given
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let refused = Properties::check(&KNOWN, &given).err()?;
        assert_eq!(refused.kind, ErrorKind::Unsupported);
        Some(refused.message)
    }

    #[test]
    fn takes_the_properties_the_driver_knows() {
        let given = [
            ("connect_timeout".to_owned(), "3".to_owned()),
            ("application_name".to_owned(), "nightly job".to_owned()),
        ];
        let properties = Properties::check(&KNOWN, &given).unwrap();
        assert_eq!(properties.text("application_name"), Some("nightly job"));
        assert_eq!(properties.text("foreign_keys"), None);
        let default = Duration::from_secs(10);
        assert_eq!(properties.connect_timeout(default).as_secs(), 3);
        let none = Properties::check(&KNOWN, &[]).unwrap();
        assert_eq!(none.connect_timeout(default), default);
    }

    #[test]
    fn says_what_is_wrong_with_the_others() {
        for (given, said) in [
            (&[("", "1")][..], "needs a name"),
            (&[("conect_timeout", "3")], "does not know"),
            (&[("connect_timeout", "0")], "a number from 1 to 3600"),
            (&[("connect_timeout", "soon")], "a number from 1 to 3600"),
            (&[("application_name", " ")], "takes a value"),
            (&[("foreign_keys", "yes")], "`on` or `off`"),
            (
                &[("connect_timeout", "3"), ("connect_timeout", "4")],
                "given twice",
            ),
        ] {
            let message = refused(given).unwrap();
            assert!(message.contains(said), "{message}");
        }
    }

    #[test]
    fn a_property_cannot_change_the_encryption() {
        for name in [
            "sslmode",
            "ssl_mode",
            "useSSL",
            "requireSSL",
            "tlsAllowInvalidCertificates",
            "tlsInsecure",
            "Encrypt",
            "TrustServerCertificate",
            "verify-server-certificate",
            "channel_binding",
            "gssencmode",
        ] {
            for value in ["disable", "true"] {
                let message = refused(&[(name, value)]).unwrap();
                assert!(message.contains("SSL mode"), "{message}");
            }
        }
    }
}
