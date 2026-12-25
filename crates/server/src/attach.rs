//! What the service tells the account service it offers (bmo-app-sdk's `docs/attach.md`), stated as it serves.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use bmo_app_attach::{Account, Fill, Offer, Section, SectionDefault};

/// The sentences the console shows of the machines, from the packs under `lang/attached/`.
const WORDS: [(&str, &str); 4] = [
  ("en", include_str!("../lang/attached/en.toml")),
  ("ja", include_str!("../lang/attached/ja.toml")),
  ("ko", include_str!("../lang/attached/ko.toml")),
  ("zh-CN", include_str!("../lang/attached/zh-CN.toml")),
];

/// The attachment, whole.
pub fn offer() -> Offer {
  Offer {
    name: BTreeMap::from([("en".to_owned(), "Nodes".to_owned())]),
    icon: "i-material-symbols-dns-outline".to_owned(),
    links: Vec::new(),
    fills: vec![Fill {
      slot: "agency/machines".to_owned(),
      settings: Default::default(),
    }],
    // The console asks this section of whoever opens the machines, its write for a machine's change.
    section: Some(Section {
      id: "monitor".to_owned(),
      default: SectionDefault::None,
      writes: true,
      open: Vec::new(),
    }),
    removal: None,
    words: words(),
  }
}

// The sentences the console shows of this service, by key and then language.
fn words() -> BTreeMap<String, BTreeMap<String, String>> {
  let mut words = BTreeMap::<String, BTreeMap<String, String>>::new();

  for (language, text) in WORDS {
    let mut pack: BTreeMap<String, BTreeMap<String, String>> =
      toml::from_str(text).expect("the words compiled in read");

    for (key, sentence) in pack.remove("words").unwrap_or_default() {
      words.entry(key).or_default().insert(language.to_owned(), sentence);
    }
  }

  words
}

/// States the attachment of a service listening at `listening`, asking again after `pause` while the account
/// service does not answer.
pub async fn announce(
  address: &str,
  token: &str,
  key: &str,
  mut listening: SocketAddr,
  pause: Duration,
) -> Result<(), String> {
  if listening.ip().is_unspecified() {
    listening.set_ip(Ipv4Addr::LOCALHOST.into());
  }

  Account::new(address, token, key)
    .announce_when_answered(&format!("http://{listening}"), &offer(), pause)
    .await
    .map_err(|why| why.to_string())
}
