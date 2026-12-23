use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use console::{Term, style};
use lockey_core::{Error, SealOptions, default_sealed_path, format::Kdf, format::Slot};
use zeroize::Zeroizing;

const MIN_PASSWORD_CHARS: usize = 10;

#[derive(Parser)]
#[command(
    name = "lockey",
    version,
    about = "Lockey: a mischievous little god who hides your folders behind a password.",
    after_help = "Developed by Terra Interactive, part of Terra Media."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Hide a folder inside a password-protected .lockey file
    #[command(visible_alias = "hide")]
    Lock {
        folder: PathBuf,
        /// Where to write the .lockey file (default: next to the folder)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Keep the original folder without asking
        #[arg(long)]
        keep: bool,
    },
    /// Bring a folder back out of a .lockey file
    #[command(visible_alias = "reveal")]
    Unlock {
        file: PathBuf,
        /// Folder to restore into (default: next to the .lockey file)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Keep the .lockey file after restoring (default: delete it, so there's no stale copy)
        #[arg(long)]
        keep: bool,
    },
    /// List what's inside without restoring anything
    Peek { file: PathBuf },
    /// Show the file's header (no password needed, reveals no names)
    Info { file: PathBuf },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Lock { folder, output, keep } => lock(&folder, output, keep),
        Cmd::Unlock { file, output, keep } => unlock(&file, output, keep),
        Cmd::Peek { file } => peek(&file),
        Cmd::Info { file } => info(&file),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\n{} {}", style("✗").red().bold(), trickster_message(&e));
            ExitCode::FAILURE
        }
    }
}

fn trickster_message(e: &anyhow::Error) -> String {
    match e.downcast_ref::<Error>() {
        Some(Error::WrongPassword) => "Nope. That's not the password. Lockey snickers and keeps the folder.".into(),
        Some(Error::Tampered) => {
            "Someone's been meddling. This file is corrupted or was tampered with, so Lockey refuses to open it.".into()
        }
        Some(Error::NotLockey) => "That isn't a .lockey file. Lockey only tricks with its own.".into(),
        _ => format!("{e:#}"),
    }
}

fn banner() {
    eprintln!();
    eprintln!("  {}  {}", style("LOCKEY").green().bold(), style("· trickery for your folders").dim());
    eprintln!("  {}", style("by Terra Interactive, part of Terra Media").dim());
    eprintln!();
}

fn lock(folder: &Path, output: Option<PathBuf>, keep: bool) -> anyhow::Result<()> {
    let folder = std::path::absolute(folder)?;
    if !folder.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    let dest = match output {
        Some(p) => p,
        None => default_sealed_path(&folder)?,
    };
    let name = folder.file_name().unwrap_or_default().to_string_lossy();

    banner();
    eprintln!("{} Before Lockey hides \"{}\":", style("⚠").yellow().bold(), name);
    eprintln!("   • There is NO password reset. Forget the password and the folder is gone for good.");
    eprintln!("   • Only Lockey can open .lockey files. Uninstalling Lockey does not delete them,");
    eprintln!("     but keep the installer somewhere safe so you can get back in.");
    eprintln!();

    let password = ask_new_password()?;

    eprintln!("\n{} Hiding the folder…", style("ᛚ").green());
    lockey_core::seal_folder(&folder, &dest, password.as_bytes(), &SealOptions::default())?;

    eprintln!("{} Making sure the hiding spot opens…", style("ᛚ").green());
    let entries = lockey_core::inspect(&dest, password.as_bytes())
        .context("the locked file failed its check, so the original folder was left alone")?;

    eprintln!(
        "\n{} \"{}\" is hidden in {} ({} items, {}).",
        style("✓").green().bold(),
        name,
        style(dest.display()).cyan(),
        entries.len(),
        human_bytes(fs::metadata(&dest)?.len()),
    );

    if keep {
        return Ok(());
    }
    eprintln!();
    eprintln!("The original folder is still there, unprotected.");
    if confirm("Delete the original folder now?")? {
        fs::remove_dir_all(&folder).with_context(|| format!("couldn't delete {}", folder.display()))?;
        eprintln!("{} Original deleted. Only the password opens it now.", style("✓").green().bold());
        eprintln!(
            "{}",
            style("  (Deleted files on SSDs can't be guaranteed unrecoverable. For very sensitive data, also use BitLocker.)")
                .dim()
        );
    } else {
        eprintln!("Left it in place. Delete it yourself once you're ready.");
    }
    Ok(())
}

fn unlock(file: &Path, output: Option<PathBuf>, keep: bool) -> anyhow::Result<()> {
    lockey_core::read_info(file)?;
    banner();
    let password = ask_password("Password: ")?;
    let parent = match output {
        Some(p) => p,
        None => std::path::absolute(file)?.parent().map(Path::to_path_buf).unwrap_or_default(),
    };

    eprintln!("\n{} Coaxing the folder back out…", style("ᛚ").green());
    let restored = lockey_core::unseal(file, password.as_bytes(), &parent)?;
    eprintln!(
        "{} Revealed at {}. Lockey hands it back… this time.",
        style("✓").green().bold(),
        style(restored.path.display()).cyan()
    );
    if restored.renamed {
        eprintln!(
            "{} A folder with that name was already there, so this one got a new name instead of overwriting it.",
            style("!").yellow().bold()
        );
    }

    if !keep {
        fs::remove_file(file).with_context(|| format!("couldn't delete {}", file.display()))?;
        eprintln!("{} Removed {}. Lock the folder again to hide it.", style("✓").green().bold(), file.display());
    }
    Ok(())
}

fn peek(file: &Path) -> anyhow::Result<()> {
    lockey_core::read_info(file)?;
    banner();
    let password = ask_password("Password: ")?;
    let entries = lockey_core::inspect(file, password.as_bytes())?;

    eprintln!();
    let mut total = 0;
    for e in &entries {
        if e.is_dir {
            let p = e.path.to_string_lossy();
            println!("  {:>10}  {}/", "", style(p.trim_end_matches(['/', '\\'])).blue());
        } else {
            total += e.size;
            println!("  {:>10}  {}", human_bytes(e.size), e.path.display());
        }
    }
    eprintln!("\n{} items, {} total. Nothing was restored.", entries.len(), human_bytes(total));
    Ok(())
}

fn info(file: &Path) -> anyhow::Result<()> {
    let h = lockey_core::read_info(file)?;
    let p = &h.params;
    println!("format version : {}", h.version);
    println!("cipher         : {}", p.cipher);
    println!("chunk size     : {}", human_bytes(p.chunk_size.into()));
    println!("compression    : {}", p.compression);
    println!("payload        : {}", p.payload);
    println!("file size      : {}", human_bytes(fs::metadata(file)?.len()));
    println!("key slots      : {}", h.slots.len());
    for (i, slot) in h.slots.iter().enumerate() {
        match slot {
            Slot::Password { kdf: Kdf::Argon2id { m_cost_kib, t_cost, p_cost, .. }, .. } => println!(
                "  [{i}] password  (argon2id, {} MiB, {t_cost} passes, {p_cost} lanes)",
                m_cost_kib / 1024
            ),
            other => println!("  [{i}] {}", other.kind()),
        }
    }
    Ok(())
}

/// Hidden input on a real terminal; one line from stdin when piped (scripts,
/// tests). EOF is an error rather than an empty password.
fn ask_password(prompt: &str) -> anyhow::Result<Zeroizing<String>> {
    let term = Term::stderr();
    term.write_str(prompt)?;
    if io::stdin().is_terminal() {
        return Ok(Zeroizing::new(term.read_secure_line()?));
    }
    let mut line = Zeroizing::new(String::new());
    if io::stdin().read_line(&mut line)? == 0 {
        bail!("no password given (input ended)");
    }
    eprintln!();
    let trimmed = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(trimmed);
    Ok(line)
}

fn ask_new_password() -> anyhow::Result<Zeroizing<String>> {
    for _ in 0..3 {
        let pw = ask_password(&format!("Choose a password (at least {MIN_PASSWORD_CHARS} characters): "))?;
        if pw.chars().count() < MIN_PASSWORD_CHARS {
            eprintln!("{} Too short. Lockey could guess that before breakfast.", style("✗").red());
            continue;
        }
        let again = ask_password("Type it again, so Lockey knows you mean it: ")?;
        if *again != *pw {
            eprintln!("{} Those don't match. Lockey isn't falling for that. Try again.", style("✗").red());
            continue;
        }
        return Ok(pw);
    }
    bail!("three strikes. Lockey got bored and wandered off. Run the command again when you're ready.")
}

fn confirm(question: &str) -> io::Result<bool> {
    eprint!("{question} [y/N] ");
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes" | "ya"))
}

fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", UNITS[u]) }
}
