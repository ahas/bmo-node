//! Who is at the PC's controls: named by the tool from its session record and agency, never by an argument. A
//! supervisor is itself; a job's session is held by its checkout, so it is named by the item its running job
//! works, which stays one across checkouts.

use node_exec_tool::caller::{Agency, Session, account};
use node_server::relations::encoded;
use serde::Serialize;

/// The run line a job's sends stand on.
const WORKER_LINE: &str = "worker";

/// One controller, as the PC is told of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Controller {
  pub key: String,
  pub label: String,
  pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
  Supervisor,
  Worker,
}

/// The controller `session` is, or why agency cannot say.
pub async fn named(session: &Session, agency: Result<&Agency, &String>) -> Result<Controller, String> {
  let unnamed =
    |why: &str| format!("Who is calling could not be read, so nothing is done on the PC: {why}");
  let agency = agency.map_err(|why| unnamed(why))?;

  if session.labels.line.as_deref() != Some(WORKER_LINE) {
    let label = supervisor_label(agency, session.agent()).await.map_err(|why| unnamed(&why))?;

    return Ok(Controller {
      key: session.agent().to_owned(),
      label,
      role: Role::Supervisor,
    });
  }

  let (item, orderer) = running_job(agency, session.agent()).await.map_err(|why| unnamed(&why))?;
  let label = match orderer {
    Some(orderer) => {
      let orderer = supervisor_label(agency, &orderer).await.map_err(|why| unnamed(&why))?;

      format!("{orderer} · Job#{item}")
    }
    None => format!("Job#{item}"),
  };

  Ok(Controller {
    key: format!("item:{item}"),
    label,
    role: Role::Worker,
  })
}

async fn supervisor_label(agency: &Agency, name: &str) -> Result<String, String> {
  let body = agency.read_ok(&format!("/supervisors/{}", encoded(name)), &[]).await?;

  body["label"]
    .as_str()
    .filter(|label| !label.is_empty())
    .map(str::to_owned)
    .ok_or_else(|| format!("agency names no supervisor {name}"))
}

/// The item of the one job whose send is running in `checkout`, and the supervisor that ordered it, where one
/// did. The job's `holderName` is not that supervisor: it may name a seat.
async fn running_job(agency: &Agency, checkout: &str) -> Result<(String, Option<String>), String> {
  let body = agency.read_ok("/jobs", &[("workerName", checkout), ("state", "running")]).await?;
  let [job] = body["items"].as_array().map(Vec::as_slice).unwrap_or_default() else {
    return Err(format!("agency names no one running job of the checkout {checkout}"));
  };
  let item =
    account(job.get("itemId")).ok_or_else(|| format!("the job running in {checkout} names no item"))?;
  let orderer = job["orderedBy"].as_str().filter(|name| !name.is_empty()).map(str::to_owned);

  Ok((item, orderer))
}
