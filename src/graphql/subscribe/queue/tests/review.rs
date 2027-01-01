//! Second review of pull request 647: what the further attempt of an execution
//! that failed does to the company of its read.

use super::*;

/// How many executions each of 12 rounds takes that follow one in which every
/// execution failed once, while each takes `statement`.
async fn after_all_failed_once(workers: usize, statement: Duration) -> Vec<usize> {
    let rounds = Rounds::new(workers, READS);
    rounds.take(|takes| {
        takes.statement = statement;
        takes.failing = FEWEST;
    });
    let failed = rounds.next().await.len();
    assert_eq!(failed, FEWEST + READS as usize, "each of them once more");
    let mut executions = Vec::new();
    for _ in 0..12 {
        executions.push(rounds.next().await.len());
    }
    executions
}

/// Every execution failed once, as when a database restarts. A quick one has its
/// reads share again after five rounds.
#[tokio::test(start_paused = true)]
async fn reads_share_again_after_all_have_failed_once() {
    for workers in [1, 8] {
        let executions = after_all_failed_once(workers, Duration::ZERO).await;
        assert!(executions[11] <= FEWEST + 1, "{executions:?}");
    }
}

/// The same, and it is slow for a while, as when all of its clients come back
/// at once. `reads_share_executions_while_all_are_slow` is what it does when
/// nothing failed: 17 executions. Now each read executes alone for as long as
/// it is slow, 500 executions, which is what keeps it slow. Without the pull
/// request it is the same.
#[tokio::test(start_paused = true)]
#[ignore = "PR 647 review 2: reads that failed once stay alone while the server is slow"]
async fn reads_share_again_after_all_have_failed_once_while_all_are_slow() {
    for workers in [1, 8] {
        let executions = after_all_failed_once(workers, SLOW * 2).await;
        println!("{workers} workers: {executions:?}");
        assert!(executions[11] <= FEWEST + 4, "{executions:?}");
    }
}

/// A read whose execution failed and then did well is like any other again, and
/// what it cost is one execution.
#[tokio::test(start_paused = true)]
async fn a_read_that_failed_once_has_company_again() {
    let rounds = Rounds::new(1, 1);
    let read = &rounds.reads[0];
    let company = || read.company.load(Ordering::Relaxed);
    rounds.take(|takes| takes.failing = 1);
    assert_eq!(rounds.next().await, [[0], [0]]);
    for has in [2, 4, 8, 16, 32] {
        assert_eq!(company(), has);
        assert_eq!(rounds.next().await, [[0]]);
    }
}

/// Reads that fail for good, each alone in its statement, execute twice each and
/// in the place they had: a read that waited behind them waits for both.
#[tokio::test(start_paused = true)]
async fn reads_that_time_out_hold_the_workers_twice_as_long() {
    const TIMEOUT: Duration = Duration::from_secs(5);
    let setup = Setup::with_workers(8);
    setup.gate.add_permits(1_000);
    {
        let mut takes = lock(&setup.takes);
        takes.reads = (1..=8).map(|read| (read, TIMEOUT * 2)).collect();
        takes.timeout = Some(TIMEOUT);
    }
    const STATEMENTS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let doomed = (1..).zip(STATEMENTS);
    let doomed = doomed.map(|(number, statement)| setup.queue(Reason::Other, number, statement));
    let doomed: Vec<_> = doomed.map(|read| tokio::spawn(read.finish(None))).collect();
    setup.taken().await;
    let started = Instant::now();
    let refresh = setup.queue(Reason::Refresh, 100, "refresh");
    assert!(refresh.finish(None).await.result.is_ok());
    let waited = started.elapsed();
    for doomed in doomed {
        let doomed = tokio::time::timeout(TIMEOUT * 100, doomed).await;
        assert!(doomed.expect("an end").unwrap().result.is_err());
    }
    let ended = started.elapsed();
    println!("a refresh waited {waited:?}, and the workers were busy for {ended:?}");
    assert_eq!((waited, ended), (TIMEOUT, TIMEOUT * 2));
}
