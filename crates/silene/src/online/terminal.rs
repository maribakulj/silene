//! `silene online`: from a machine and a name to an address in the browser.

use std::fs;
use std::io::{IsTerminal, stdin};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail, ensure};
use serde::de::DeserializeOwned;
use silene_server::admin::{Authority, DomainReport, Finding, Online, OnlineState};
use time::OffsetDateTime;

use super::{Ask, domain};
use crate::config::Settings;
use crate::instance::{self, Running};
use crate::say;

#[derive(Debug, Default, PartialEq)]
pub struct Wish {
    pub domain: Option<String>,
    pub contact: Option<String>,
    pub agreed: bool,
    pub only_check: bool,
    pub letter: bool,
    pub leave: bool,
    /// The files of the institution's certificate.
    pub own: Option<(PathBuf, PathBuf)>,
}

pub fn run(settings: &Settings, wish: Wish) -> Result<ExitCode> {
    if let (true, Some(domain)) = (wish.letter, &wish.domain) {
        println!("{}", domain::letter(domain, &settings.online.authority));
        return Ok(ExitCode::SUCCESS);
    }
    let running = instance::running(&settings.data)?;
    let Some(domain) = wish.domain else {
        let ask = if wish.leave { Ask::Leave } else { Ask::State };
        describe(&get(&running, &ask)?);
        return Ok(ExitCode::SUCCESS);
    };
    if let Some((chain, key)) = wish.own {
        let read =
            |path: &Path| fs::read_to_string(path).with_context(|| path.display().to_string());
        let ask = Ask::Use {
            domain,
            chain: read(&chain)?,
            key: read(&key)?,
        };
        describe(&get(&running, &ask)?);
        return welcome(&running);
    }

    let report: DomainReport = get(&running, &Ask::Check(domain))?;
    let domain = report.domain.clone();
    for finding in &report.findings {
        eprintln!("[!!] {}\n     {}", finding.text, finding.remedy);
    }
    if !report.is_ready() {
        eprintln!(
            "{}",
            say!(
                "Pour préparer la demande au service informatique : silene online {domain} --letter",
                "To prepare the request to the IT department: silene online {domain} --letter"
            )
        );
        return Ok(ExitCode::FAILURE);
    }
    println!(
        "{}",
        say!(
            "[ok] {domain} mène à cet ordinateur.",
            "[ok] {domain} leads to this computer."
        )
    );
    if wish.only_check {
        return Ok(ExitCode::SUCCESS);
    }

    let agreed = wish.agreed || agree(&get(&running, &Ask::Authority)?)?;
    let ask = Ask::Obtain {
        domain,
        contact: wish.contact,
        agreed,
    };
    describe(&get(&running, &ask)?);
    welcome(&running)
}

/// Starts the service of this computer, for its administrator.
pub fn start_service() -> Result<()> {
    let is_service = [
        "/run/systemd/system",
        "/usr/lib/systemd/system/silene.service",
    ]
    .iter()
    .all(|path| Path::new(path).exists());
    if !is_service || !crate::config::is_root() {
        return Ok(());
    }
    let done = Command::new("systemctl")
        .args(["enable", "--now", "--quiet", "silene"])
        .status()?;
    ensure!(
        done.success(),
        say!(
            "Le service n'a pas démarré : journalctl -u silene",
            "The service did not start: journalctl -u silene"
        )
    );
    Ok(())
}

fn get<T: DeserializeOwned>(running: &Running, ask: &Ask) -> Result<T> {
    match running.ask_online(ask)? {
        Ok(answer) => Ok(answer),
        Err(Finding { text, remedy, .. }) => bail!("{text} {remedy}"),
    }
}

fn agree(authority: &Authority) -> Result<bool> {
    let name = &authority.name;
    let terms = authority.terms.as_deref().unwrap_or("-");
    println!(
        "{}",
        say!(
            "Le certificat HTTPS est donné par {name}. Le demander, c'est accepter ses conditions :\n{terms}",
            "The HTTPS certificate is given by {name}. Asking for it means agreeing to its terms:\n{terms}"
        )
    );
    ensure!(
        stdin().is_terminal(),
        say!(
            "Pour les accepter dans un script : --agree",
            "To agree in a script: --agree"
        )
    );
    let word = say!("oui", "yes");
    println!(
        "{}",
        say!(
            "Les acceptez-vous ? Écrivez « {word} » :",
            "Do you agree? Write \"{word}\":"
        )
    );
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_lowercase() == word)
}

fn describe(online: &Online) {
    let name = online.domain.as_deref().unwrap_or_default();
    let until = online
        .ends
        .and_then(|ends| OffsetDateTime::from_unix_timestamp(ends).ok())
        .map(|ends| ends.date().to_string())
        .unwrap_or_default();
    let text = match online.state {
        OnlineState::Off => say!("Aucune adresse publique.", "No public address."),
        OnlineState::Asking => say!(
            "Une demande de certificat est en cours.",
            "A certificate is being requested."
        ),
        OnlineState::On if online.own_certificate => say!(
            "[ok] https://{name} répond, avec le certificat de votre établissement, valable jusqu'au {until}.",
            "[ok] https://{name} answers, with the certificate of your institution, valid until {until}."
        ),
        OnlineState::On => say!(
            "[ok] https://{name} répond. Son certificat va jusqu'au {until} ; Silene le renouvellera avant.",
            "[ok] https://{name} answers. Its certificate lasts until {until}; Silene will renew it before."
        ),
    };
    println!("{text}");
    if let Some(trouble) = &online.trouble {
        println!("[!!] {}\n     {}", trouble.text, trouble.remedy);
    }
}

fn welcome(running: &Running) -> Result<ExitCode> {
    let link = running.ask("link")?;
    println!(
        "{}",
        say!(
            "\nLa suite se passe dans votre navigateur. Ouvrez cette adresse, valable une fois pendant 30 minutes :\n{link}\nPour une autre : silene open --print",
            "\nThe rest happens in your browser. Open this address, valid once within 30 minutes:\n{link}\nFor another one: silene open --print"
        )
    );
    Ok(ExitCode::SUCCESS)
}
