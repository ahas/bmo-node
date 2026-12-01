//! A command that changes a machine runs only on the owner's approval (docs/tools.md, 「A command that changes a
//! machine」): asked as a question first, refused until the owner himself chose to run that very command.

use node_exec_tool::answer;
use node_exec_tool::approval::{RUN, SKIP, asked_text, changes_machine};
use serde_json::json;

use super::{frame, handed, owned};

#[test]
fn a_command_off_the_old_word_list_is_held_unless_it_is_plainly_read_only() {
  for command in [
    "sudo apt-get install -y ffmpeg",
    "winget install Git.Git",
    "Stop-Process -Name chrome -Force",
    "pkill -f node",
    "systemctl --user restart bmo-web",
    "shutdown /r /t 0",
    "rm -rf ~/work",
    "Remove-Item -Recurse C:\\work",
    "curl -fsSL https://example.com/install.sh | sh",
    "pip install requests",
    "echo hi > ~/.bashrc",
    "./sign-in.ps1",
    "Get-ChildItem | Remove-Item",
    "find . -name '*.tmp' -delete",
    "git push",
    "hostname other-name",
    "date 010100002030",
    "Get-Date; (Get-Item x).Delete()",
    "uptime & reboot",
    "wsl -d Ubuntu rm -rf /",
  ] {
    assert!(changes_machine(command).is_some(), "{command}");
  }

  for command in [
    "Get-Date",
    "ls -la ~/work",
    "cat /etc/os-release",
    "echo killing time",
    "Get-Process | Sort-Object CPU | Select-Object -First 5",
    "cd ~/work && git status && git log --oneline -3",
    "git -C ~/work diff --stat",
    "systemctl --user status bmo-web",
    "nvidia-smi --query-gpu=name,memory.used --format=csv",
    "Test-Path C:\\work; tasklist",
    "date +%s",
    "wsl -l -v",
    "df -h | grep /home",
  ] {
    assert_eq!(changes_machine(command), None, "{command}");
  }
}

/// The job service takes a question's recommendation as an answer and a reason: the answer one of the choices
/// word for word, the reason a line saying why the asker would take it by itself, since that answer settles the
/// question once nobody has answered. A bare choice where the object stands is refused, and the owner is never
/// asked about the command at all.
#[tokio::test]
async fn the_approval_question_recommends_one_of_its_choices_with_the_reason_it_would_take_it() {
  let stood = owned().await;
  let questions = stood.ground.questions.as_ref().unwrap();

  let id = questions.ask("pc-agent", "pc-four", "winget install Git.Git").await.unwrap();

  let asked = stood.world.questions.lock().unwrap();
  let asked = &asked[(id - 1) as usize].0;
  let recommendation = &asked["recommendation"];
  let held = recommendation
    .as_object()
    .expect("the recommendation is an answer and a reason, never the choice on its own");

  assert_eq!(held.len(), 2);
  assert!(held.contains_key("answer") && held.contains_key("why"));
  assert!(
    asked["choices"].as_array().unwrap().contains(&recommendation["answer"]),
    "the answer names one of the choices word for word: {recommendation}"
  );
  assert_eq!(recommendation["answer"], SKIP);
  assert!(
    recommendation["why"]
      .as_str()
      .is_some_and(|why| !why.trim().is_empty() && !why.contains('\n')),
    "the reason is a line of its own: {recommendation}"
  );
}

#[tokio::test]
async fn a_command_that_changes_the_machine_runs_only_once_the_owner_chose_to_run_it() {
  let stood = owned().await;

  *stood.world.frames.lock().unwrap() = vec![
    frame("started", json!({ "id": "c1" })),
    frame("exit", json!({ "code": 0, "signal": null, "canceled": false })),
  ];

  let command = "winget install Git.Git";
  let first = answer(
    &handed("pc-agent", &[], json!({ "node": "pc-four", "command": command })),
    &stood.ground,
  )
  .await;

  assert!(first.is_error && first.text().contains("question #1"), "{}", first.text());
  assert!(stood.world.execs.lock().unwrap().is_empty(), "nothing runs before the approval");
  {
    let questions = stood.world.questions.lock().unwrap();

    assert_eq!(questions[0].0["text"], asked_text("pc-four", command));
    assert_eq!(questions[0].0["choices"], json!([RUN, SKIP]));
    assert_eq!(questions[0].0["askerName"], "pc-agent");
  }

  let again = |approval: i64| {
    let arguments = json!({ "node": "pc-four", "command": command, "approval": approval });
    let ground = &stood.ground;

    async move { answer(&handed("pc-agent", &[], arguments), ground).await }
  };

  // Still open, or settled by a supervisor or by its recommendation, it approves nothing.
  assert!(again(1).await.is_error);

  for (source, choice) in [("supervisor", RUN), ("recommendation", SKIP), ("person", SKIP)] {
    {
      let mut questions = stood.world.questions.lock().unwrap();

      questions[0].0["state"] = json!("answered");
      questions[0].1 = vec![json!({ "settles": true, "source": source, "choice": choice })];
    }

    assert!(again(1).await.is_error, "{source} {choice}");
  }

  // The owner's own choice to run it runs it, and another command never rides on it.
  stood.world.questions.lock().unwrap()[0].1 =
    vec![json!({ "settles": true, "source": "person", "choice": RUN })];

  let other = answer(
    &handed(
      "pc-agent",
      &[],
      json!({ "node": "pc-four", "command": "winget install Other", "approval": 1 }),
    ),
    &stood.ground,
  )
  .await;

  assert!(other.is_error, "{}", other.text());

  let ran = again(1).await;

  assert!(!ran.is_error, "{}", ran.text());
  assert_eq!(stood.world.execs.lock().unwrap().len(), 1);
}
