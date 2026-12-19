//! CLI entrypoint for `hesabix-migrate` (`Plan 009`).

use hesabix_migrate::cli::MigrateArgs;
use hesabix_migrate::loader::run_migration;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let args = match MigrateArgs::parse_from(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    match run_migration(&args).await {
        Ok(report) => {
            println!(
                "migration completed: dry_run={} verify_only={} parity_passed={}",
                report.dry_run, report.verify_only, report.parity.passed
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("migration aborted: {err}");
            ExitCode::FAILURE
        }
    }
}
