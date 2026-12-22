//! The conversation with the authority that gives certificates (ACME). It
//! checks the name by asking for a page on port 80.

use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Error, Identifier, NewAccount,
    NewOrder, OrderStatus, Problem, RetryPolicy,
};
use serde::Deserialize;
use silene_server::admin::{Authority, Finding};

use super::{ACCOUNT, About, Answers, finding, lock, write_private};
use crate::config::OnlineSettings;
use crate::instance::create_private_dir;
use crate::say;

const PATIENCE: RetryPolicy = RetryPolicy::new().timeout(Duration::from_secs(90));

pub async fn authority(settings: &OnlineSettings) -> Result<Authority> {
    #[derive(Deserialize)]
    struct Directory {
        #[serde(default)]
        meta: Meta,
    }
    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        terms_of_service: Option<String>,
    }
    let mut client = reqwest::Client::builder()
        // The rest of the conversation goes through none either.
        .no_proxy()
        // Required by RFC 8555.
        .user_agent(concat!("silene/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20));
    if let Some(root) = &settings.authority_root {
        client = client.tls_certs_only([reqwest::Certificate::from_pem(&fs::read(root)?)?]);
    }
    let directory: Directory = client
        .build()?
        .get(&settings.authority)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let name = if settings.is_public_authority() {
        "Let's Encrypt".to_owned()
    } else {
        let address = reqwest::Url::parse(&settings.authority)?;
        address.host_str().unwrap_or_default().to_owned()
    };
    Ok(Authority {
        name,
        terms: directory.meta.terms_of_service,
    })
}

/// The certificate with those of its authority, and its key, in PEM.
pub async fn certificate(
    settings: &OnlineSettings,
    folder: &Path,
    about: &About,
    answers: &Answers,
) -> Result<(String, String), Finding> {
    let account = account(settings, folder, about).await.map_err(explain)?;
    let names = [Identifier::Dns(about.domain.clone())];
    let mut order = match account.new_order(&NewOrder::new(&names)).await {
        Ok(order) => order,
        Err(error) => {
            // The authority forgot it: the next attempt opens another one.
            if matches!(&error, Error::Api(problem) if kind(problem) == "accountDoesNotExist") {
                fs::remove_file(folder.join(ACCOUNT)).ok();
            }
            return Err(explain(error));
        }
    };
    let mut tokens = Vec::new();
    let ended = async {
        let mut authorizations = order.authorizations();
        while let Some(next) = authorizations.next().await {
            let mut authorization = next?;
            if authorization.status == AuthorizationStatus::Valid {
                continue;
            }
            let mut challenge = authorization
                .challenge(ChallengeType::Http01)
                .ok_or(Error::Unsupported("http-01"))?;
            let token = challenge.token.clone();
            let answer = challenge.key_authorization().as_str().to_owned();
            lock(answers).insert(token.clone(), answer);
            tokens.push(token);
            challenge.set_ready().await?;
        }
        order.poll_ready(&PATIENCE).await
    }
    .await;
    for token in tokens {
        lock(answers).remove(&token);
    }
    match ended {
        Ok(OrderStatus::Ready) => {}
        Ok(_) => return Err(refusal(&mut order).await),
        Err(error) => return Err(explain(error)),
    }
    let key = order.finalize().await.map_err(explain)?;
    let chain = order.poll_certificate(&PATIENCE).await.map_err(explain)?;
    Ok((chain, key))
}

/// The account of the last time at this authority, or a new one.
async fn account(
    settings: &OnlineSettings,
    folder: &Path,
    about: &About,
) -> Result<Account, Error> {
    #[derive(serde::Serialize, Deserialize)]
    struct Kept {
        authority: String,
        credentials: AccountCredentials,
    }
    let builder = || match &settings.authority_root {
        Some(root) => Account::builder_with_root(root),
        None => Account::builder(),
    };
    let path = folder.join(ACCOUNT);
    let kept = fs::read(&path)
        .ok()
        .and_then(|kept| serde_json::from_slice::<Kept>(&kept).ok())
        .filter(|kept| kept.authority == settings.authority);
    if let Some(kept) = kept {
        return builder()?.from_credentials(kept.credentials).await;
    }
    let contact = about.contact.as_ref().map(|mail| format!("mailto:{mail}"));
    let contact: Vec<&str> = contact.iter().map(String::as_str).collect();
    let (account, credentials) = builder()?
        .create(
            &NewAccount {
                contact: &contact,
                // `Front::obtain` has refused otherwise.
                terms_of_service_agreed: true,
                only_return_existing: false,
            },
            settings.authority.clone(),
            None,
        )
        .await?;
    let kept = serde_json::to_vec(&Kept {
        authority: settings.authority.clone(),
        credentials,
    })?;
    create_private_dir(folder)
        .and_then(|()| write_private(&path, &kept).context("account"))
        .map_err(|error| Error::Other(error.into()))?;
    Ok(account)
}

/// Why the authority was not convinced.
async fn refusal(order: &mut instant_acme::Order) -> Finding {
    let mut authorizations = order.authorizations();
    while let Some(Ok(authorization)) = authorizations.next().await {
        for challenge in &authorization.challenges {
            if let Some(problem) = &challenge.error {
                return translate(problem);
            }
        }
    }
    explain(Error::Str("the authority gave no reason"))
}

fn explain(error: Error) -> Finding {
    match error {
        Error::Api(problem) => translate(&problem),
        error => unreachable(error.into()),
    }
}

pub fn unreachable(error: anyhow::Error) -> Finding {
    tracing::warn!("the authority did not answer: {error:#}");
    finding(
        "authority_unreachable",
        true,
        say!(
            "L'autorité qui donne les certificats n'a pas répondu.",
            "The authority that gives certificates did not answer."
        ),
        say!(
            "Vérifiez que cet ordinateur peut aller sur Internet, puis recommencez. Le détail est dans le journal.",
            "Check that this computer can reach the Internet, then try again. The log has the details."
        ),
    )
}

/// `rateLimited`, from `urn:ietf:params:acme:error:rateLimited`.
fn kind(problem: &Problem) -> &str {
    let name = problem.r#type.as_deref().unwrap_or_default();
    name.rsplit(':').next().unwrap_or_default()
}

/// The reasons of RFC 8555, section 6.7, that a person can act upon.
fn translate(problem: &Problem) -> Finding {
    let detail = problem.detail.as_deref().unwrap_or_default();
    let ask_it = || {
        say!(
            "Envoyez la demande préparée par Silene à votre service informatique : elle dit quoi ouvrir.",
            "Send the request prepared by Silene to your IT department: it says what to open."
        )
    };
    let (code, text, remedy) = match kind(problem) {
        "connection" | "tls" => (
            "closed_from_outside",
            say!(
                "Depuis Internet, cet ordinateur ne répond pas sur le port 80.",
                "From the Internet, this computer does not answer on port 80."
            ),
            ask_it(),
        ),
        "dns" => (
            "name_unknown_outside",
            say!(
                "Depuis Internet, ce nom ne mène nulle part.",
                "From the Internet, this name leads nowhere."
            ),
            ask_it(),
        ),
        "unauthorized" | "incorrectResponse" => (
            "name_elsewhere_outside",
            say!(
                "Depuis Internet, ce nom mène à un autre ordinateur que celui-ci.",
                "From the Internet, this name leads to another computer than this one."
            ),
            ask_it(),
        ),
        "caa" => (
            "authority_not_allowed",
            say!(
                "Le propriétaire de ce nom n'autorise pas cette autorité à lui donner un certificat.",
                "The owner of this name does not let this authority give it a certificate."
            ),
            say!(
                "Demandez à votre service informatique un enregistrement CAA pour cette autorité, ou un certificat à donner à Silene.",
                "Ask your IT department for a CAA record for this authority, or for a certificate to give Silene."
            ),
        ),
        "rateLimited" => (
            "too_many_requests",
            say!(
                "Trop de certificats ont été demandés pour ce nom.",
                "Too many certificates were requested for this name."
            ),
            say!(
                "Recommencez dans quelques heures.",
                "Try again in a few hours."
            ),
        ),
        "rejectedIdentifier" => (
            "name_refused",
            say!(
                "L'autorité ne donne pas de certificat pour ce nom.",
                "The authority gives no certificate for this name."
            ),
            say!(
                "Choisissez un nom qui appartient à votre établissement.",
                "Choose a name that belongs to your institution."
            ),
        ),
        "invalidContact" | "unsupportedContact" => (
            "contact_refused",
            say!(
                "L'autorité refuse cette adresse électronique.",
                "The authority refuses this email address."
            ),
            say!(
                "Donnez-en une autre, ou aucune.",
                "Give another one, or none."
            ),
        ),
        _ => (
            "authority_refused",
            say!(
                "L'autorité a refusé : {detail}",
                "The authority refused: {detail}"
            ),
            say!("Recommencez plus tard.", "Try again later."),
        ),
    };
    finding(code, true, text, remedy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_refusal_has_a_code_and_a_way_out() {
        for (kind, code) in [
            ("connection", "closed_from_outside"),
            ("dns", "name_unknown_outside"),
            ("caa", "authority_not_allowed"),
            ("serverInternal", "authority_refused"),
        ] {
            let problem: Problem = serde_json::from_value(serde_json::json!({
                "type": format!("urn:ietf:params:acme:error:{kind}"),
                "detail": "words of the authority",
            }))
            .unwrap();
            let finding = translate(&problem);
            assert_eq!(finding.code, code);
            assert!(finding.blocks && !finding.remedy.is_empty());
        }
    }
}
