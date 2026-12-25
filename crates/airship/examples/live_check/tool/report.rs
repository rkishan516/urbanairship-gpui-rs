//! A run told twice: as `result.json`, and as a table for the one who started it.

use super::{
    out::{Console, Output},
    record::Exchange,
    run::{END, Problem, RESULT, Report, START, Served, StepReport, state_name},
};

/// A note in the table is cut to this. The whole of it is in the file.
const NOTE_WIDTH: usize = 96;

pub fn write(report: &Report, output: &Output) -> Result<(), String> {
    let result = serde_json::to_value(report);
    let result = result.map_err(|error| format!("cannot write {RESULT}: {error}"))?;
    output.write_json(RESULT, &result)
}

pub fn print(report: &Report, output: &Output, console: &mut Console) {
    table(report, console);
    console.line("");
    failures(report, console);
    problems(&report.problems, console);
    in_app(report, console);
    project(report, console);
    if let Some(dir) = &report.storage.left_on_disk {
        console.line(format!(
            "the install of this run could not be removed: {dir}"
        ));
    }
    for note in &report.notes {
        console.line(format!("note: {note}"));
    }
    let requests = &report.requests;
    let unanswered = match requests.without_answer {
        0 => String::new(),
        count => format!(", {count} without an answer"),
    };
    console.line(format!(
        "{} recorded{unanswered}; {} in {}",
        counted(requests.started, "request"),
        counted(report.files.len(), "file"),
        output.dir().display()
    ));
}

/// One row for each step, and one for what the SDK sent before the first and after the last.
fn table(report: &Report, console: &mut Console) {
    let mut rows = vec![["#", "op", "result", "ms", "http", "note"].map(str::to_owned)];
    let aside = |name: &str, ms: String, requests: &[Exchange], note: &str| {
        let cells = ["", name, "", ms.as_str(), &statuses(requests), note];
        cells.map(str::to_owned)
    };
    if !report.before_first_step.is_empty() {
        let note = "sent by the SDK on its own when it started";
        rows.push(aside(START, String::new(), &report.before_first_step, note));
    }
    rows.extend(report.steps.iter().map(row));
    if !report.after_last_step.is_empty() {
        let note = "sent by the SDK while it shut down";
        let ms = report.shutdown.ms.to_string();
        rows.push(aside(END, ms, &report.after_last_step, note));
    }
    let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max();
    let widths = [0, 1, 2, 3, 4].map(|column| width(column).unwrap_or_default());
    for [index, op, result, ms, http, note] in &rows {
        let line = format!(
            "{index:>0$}  {op:<1$}  {result:<2$}  {ms:>3$}  {http:<4$}  {note}",
            widths[0], widths[1], widths[2], widths[3], widths[4],
        );
        console.line(line.trim_end());
    }
}

fn row(step: &StepReport) -> [String; 6] {
    let result = match (step.skipped, step.ok) {
        (true, _) => "skipped",
        (false, true) => "ok",
        (false, false) => "FAILED",
    };
    let note = step.error.as_deref().or(step.note.as_deref());
    [
        step.index.to_string(),
        step.op.clone(),
        result.to_owned(),
        step.ms.to_string(),
        statuses(&step.requests),
        short(note.unwrap_or_default()),
    ]
}

/// The statuses in the order the requests started, with equal neighbours counted: `200x3`.
fn statuses(requests: &[Exchange]) -> String {
    let mut runs: Vec<(String, usize)> = Vec::new();
    for request in requests {
        let status = match request.status {
            Some(status) => status.to_string(),
            None => "err".to_owned(),
        };
        match runs.last_mut() {
            Some((last, count)) if *last == status => *count += 1,
            _ => runs.push((status, 1)),
        }
    }
    let counted = |(status, count): &(String, usize)| match count {
        1 => status.clone(),
        _ => format!("{status}x{count}"),
    };
    match runs.as_slice() {
        [] => "-".to_owned(),
        runs => runs.iter().map(counted).collect::<Vec<_>>().join(" "),
    }
}

fn short(note: &str) -> String {
    let line = note.lines().next().unwrap_or_default();
    if line.chars().count() <= NOTE_WIDTH {
        return line.to_owned();
    }
    let kept: String = line.chars().take(NOTE_WIDTH - 3).collect();
    format!("{kept}...")
}

fn failures(report: &Report, console: &mut Console) {
    let steps = report.steps.len();
    let failed: Vec<&StepReport> = report
        .steps
        .iter()
        .filter(|it| !it.ok && !it.skipped)
        .collect();
    let no_window = report.steps.iter().filter(|it| it.ok && it.skipped).count();
    let not_run = report
        .steps
        .iter()
        .filter(|it| !it.ok && it.skipped)
        .count();
    match no_window {
        0 => {}
        1 => console.line(format!(
            "1 of the {steps} steps needs a window and was skipped"
        )),
        _ => console.line(format!(
            "{no_window} of the {steps} steps need a window and were skipped"
        )),
    }
    match failed.len() {
        0 => console.line(format!("no step failed ({})", counted(steps, "step"))),
        1 => console.line("1 step failed:"),
        count => console.line(format!("{count} steps failed:")),
    }
    for step in failed {
        let error = step.error.as_deref().unwrap_or_default();
        console.line(format!("  {} {}: {error}", step.index, step.op));
    }
    let rest = match not_run {
        0 => String::new(),
        1 => ": 1 step was not run".to_owned(),
        _ => format!(": {not_run} steps were not run"),
    };
    if let Some(place) = &report.interrupted {
        console.line(format!("the run was interrupted {place}{rest}"));
    } else if report.stopped {
        console.line(format!("the run stopped there{rest}"));
    }
}

fn problems(problems: &[Problem], console: &mut Console) {
    if !problems.is_empty() {
        let count = counted(problems.len(), "problem");
        console.line(format!("{count} with the requests or the shutdown:"));
    }
    for problem in problems {
        console.line(format!("  {}", told(problem)));
    }
}

/// What went wrong and where: `2 contact.attributes: POST /api/contacts/1: status 403`.
fn told(problem: &Problem) -> String {
    let step = problem.step.map(|step| format!("{step} "));
    let mut line = format!("{}{}: ", step.unwrap_or_default(), problem.op);
    if let (Some(method), Some(path)) = (problem.method, &problem.path) {
        line.push_str(&format!("{method} {path}: "));
    }
    match problem.status {
        Some(status) => line.push_str(&format!("status {status}")),
        None => line.push_str(problem.error.as_deref().unwrap_or_default()),
    }
    line
}

fn in_app(report: &Report, console: &mut Console) {
    let ready = &report.ready_to_display;
    console.line(handed_over(ready.len()));
    for message in ready {
        let how = message.presentation.as_deref().unwrap_or_default();
        console.line(format!(
            "  at {} ms: {} {:?}, {} {how}",
            message.t_ms,
            message.id,
            message.name,
            display_type(message.display_type),
        ));
    }
    for message in &report.embedded {
        console.line(format!(
            "  in the embedded view {}: {} {:?}",
            message.embedded_id, message.id, message.name
        ));
    }
    if !report.delegate_calls.is_empty() {
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for call in &report.delegate_calls {
            match counts
                .iter_mut()
                .find(|(callback, _)| *callback == call.callback)
            {
                Some((_, count)) => *count += 1,
                None => counts.push((call.callback, 1)),
            }
        }
        let counts = counts
            .iter()
            .map(|(callback, count)| format!("{callback} x{count}"));
        console.line(format!(
            "  display delegate: {}",
            counts.collect::<Vec<_>>().join(", ")
        ));
    }
    let in_engine: Vec<_> = report
        .schedules
        .iter()
        .filter(|it| it.is_in_engine)
        .collect();
    if !in_engine.is_empty() {
        let mut states: Vec<&str> = in_engine.iter().map(|it| state_name(it.state)).collect();
        states.sort_unstable();
        states.dedup();
        let counted = states.iter().map(|state| {
            let count = in_engine.iter().filter(|it| state_name(it.state) == *state);
            format!("{} {state}", count.count())
        });
        console.line(format!(
            "  schedules in the engine after the last step: {}",
            counted.collect::<Vec<_>>().join(", ")
        ));
    }
}

fn display_type(display_type: airship::DisplayType) -> String {
    let name = serde_json::to_value(display_type).ok();
    let name = name.and_then(|name| Some(name.as_str()?.to_owned()));
    name.unwrap_or_default()
}

fn project(report: &Report, console: &mut Console) {
    for line in served(&report.project) {
        console.line(line);
    }
}

/// A number with its noun: `1 message`, `2 messages`.
fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

fn handed_over(count: usize) -> String {
    match count {
        0 => "no in-app message was handed over for display".to_owned(),
        1 => "1 in-app message was handed over for display".to_owned(),
        _ => format!("{count} in-app messages were handed over for display"),
    }
}

/// What the project serves, as far as this run came to know it.
fn served(served: &Served) -> Vec<String> {
    if served.remote_data_answers == 0 {
        // An install that is kept has the data from an earlier run, and the server then answers
        // that nothing changed. That is not a project without automations.
        let unknown = "the SDK received no remote data in this run, so what the project has \
                       set up is not known here";
        return vec![unknown.to_owned()];
    }
    let mut lines = Vec::new();
    if served.app_answers == 0 {
        // The server sends the data of a contact that is new to the install, and answers that
        // the data of the app has not changed. The automations for everyone are in the latter.
        let unknown = "the SDK received remote data for the contact only in this run, so what \
                       the project serves to everyone is not known here";
        lines.push(unknown.to_owned());
        if served.automations == 0 {
            return lines;
        }
        lines.push(format!(
            "  to the contact it serves {}: {}, of which this SDK can display {}",
            counted(served.automations, "automation"),
            counted(served.messages, "message"),
            served.can_display
        ));
    } else {
        lines.push(format!(
            "the project serves {} in {} with remote data: {}, of which this SDK can display {}",
            counted(served.automations, "automation"),
            counted(served.remote_data_answers, "answer"),
            counted(served.messages, "message"),
            served.can_display
        ));
    }
    for message in &served.cannot_display {
        let name = message.name.as_deref().unwrap_or_default();
        lines.push(format!(
            "  cannot display {} {name:?}: {}",
            message.id,
            short(&message.why)
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(status: Option<u16>) -> Exchange {
        Exchange {
            seq: 1,
            t_ms: 0,
            method: "GET",
            path: "/".to_owned(),
            status,
            error: None,
        }
    }

    #[test]
    fn statuses_are_told_in_order_with_equal_neighbours_counted() {
        let requests: Vec<Exchange> = [Some(200), Some(200), Some(201), None, Some(200)]
            .into_iter()
            .map(request)
            .collect();

        assert_eq!(statuses(&requests), "200x2 201 err 200");
        assert_eq!(statuses(&[]), "-");
    }

    #[test]
    fn a_count_takes_the_noun_in_its_number() {
        assert_eq!(counted(0, "file"), "0 files");
        assert_eq!(counted(1, "file"), "1 file");
        assert_eq!(counted(2, "file"), "2 files");
    }

    #[test]
    fn the_messages_handed_over_are_told_in_a_sentence() {
        assert_eq!(
            handed_over(0),
            "no in-app message was handed over for display"
        );
        assert_eq!(
            handed_over(1),
            "1 in-app message was handed over for display"
        );
        assert_eq!(
            handed_over(2),
            "2 in-app messages were handed over for display"
        );
    }

    /// A run in which one of the answers, if any came, was for the app.
    fn project(answers: usize, messages: usize) -> Served {
        Served {
            remote_data_answers: answers,
            app_answers: answers.min(1),
            automations: messages,
            messages,
            can_display: messages,
            cannot_display: Vec::new(),
        }
    }

    #[test]
    fn a_run_without_remote_data_does_not_say_that_the_project_serves_nothing() {
        let lines = served(&project(0, 0));

        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("received no remote data"), "{lines:?}");
        assert!(!lines[0].contains("serves"), "{lines:?}");
    }

    #[test]
    fn remote_data_for_the_contact_alone_does_not_tell_what_everyone_is_served() {
        let nothing_for_the_contact = Served {
            app_answers: 0,
            ..project(3, 0)
        };
        let a_message_for_the_contact = Served {
            app_answers: 0,
            ..project(1, 1)
        };

        assert_eq!(
            served(&nothing_for_the_contact),
            [
                "the SDK received remote data for the contact only in this run, so what the \
                 project serves to everyone is not known here"
            ]
        );
        assert_eq!(
            served(&a_message_for_the_contact),
            [
                "the SDK received remote data for the contact only in this run, so what the \
                 project serves to everyone is not known here",
                "  to the contact it serves 1 automation: 1 message, of which this SDK can \
                 display 1"
            ]
        );
    }

    #[test]
    fn what_the_project_serves_is_told_in_a_sentence() {
        assert_eq!(
            served(&project(1, 1)),
            [
                "the project serves 1 automation in 1 answer with remote data: 1 message, of \
              which this SDK can display 1"
            ]
        );
        assert_eq!(
            served(&project(3, 2)),
            [
                "the project serves 2 automations in 3 answers with remote data: 2 messages, of \
              which this SDK can display 2"
            ]
        );
    }

    #[test]
    fn a_long_note_is_cut_to_one_short_line() {
        let long = format!("{}\nsecond line", "x".repeat(200));

        let cut = short(&long);

        assert_eq!(cut.chars().count(), NOTE_WIDTH);
        assert!(cut.ends_with("..."));
        assert_eq!(short("first\nsecond"), "first");
    }
}
