use std::path::Path;
use std::process::Command;

pub fn is_git_repo(path: &Path) -> bool {
    let mut command = Command::new("git");
    command
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

pub fn add_worktree(repo: &Path, dest: &Path, branch: &str) -> Result<(), String> {
    if dest.join(".git").exists() || dest.join("HEAD").exists() {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let output = Command::new("git")
        .args([
            "worktree",
            "add",
            "-b",
            branch,
            dest.to_str().ok_or("worktree path is not utf-8")?,
            "HEAD",
        ])
        .current_dir(repo)
        .output()
        .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).to_string())
    }
}

pub fn capture(worktree: &Path, thread_id: &str, ordinal: i64) -> Result<String, String> {
    let index = worktree.join(".niubia-index");
    let run = |args: &[&str]| git(worktree, args, Some(&index));
    run(&["add", "-A"])?;
    let tree = git_stdout(worktree, &["write-tree"], Some(&index))?;
    let commit = git_stdout(
        worktree,
        &["commit-tree", tree.trim(), "-m", "niubia checkpoint"],
        None,
    )?;
    let reference = format!("refs/niubia/checkpoints/{thread_id}/{ordinal}");
    run_git(worktree, &["update-ref", &reference, commit.trim()], None)?;
    Ok(commit.trim().to_string())
}

pub fn read_tree(worktree: &Path, commit: &str) -> Result<(), String> {
    run_git(worktree, &["read-tree", commit], None)?;
    run_git(worktree, &["checkout-index", "-a", "-f"], None)?;
    Ok(())
}

pub fn diff(worktree: &Path) -> Result<String, String> {
    git_stdout(worktree, &["diff", "--", "."], None)
}

pub fn commit_all(worktree: &Path, message: &str) -> Result<(), String> {
    run_git(worktree, &["add", "-A"], None)?;
    run_git(worktree, &["commit", "-m", message], None)
}

pub fn push_head(worktree: &Path) -> Result<(), String> {
    run_git(worktree, &["push", "origin", "HEAD"], None)
}

pub fn update_ref(worktree: &Path, reference: &str, commit: &str) -> Result<(), String> {
    run_git(worktree, &["update-ref", reference, commit], None)
}

pub fn head_commit(worktree: &Path) -> Result<String, String> {
    let head = git_stdout(worktree, &["rev-parse", "HEAD"], None)?;
    Ok(head.trim().to_string())
}

fn git(worktree: &Path, args: &[&str], index: Option<&Path>) -> Result<(), String> {
    run_git(worktree, args, index)
}

fn git_stdout(worktree: &Path, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let output = command(worktree, args, index)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).to_string())
    }
}

fn run_git(worktree: &Path, args: &[&str], index: Option<&Path>) -> Result<(), String> {
    let output = command(worktree, args, index)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).to_string())
    }
}

fn command(
    worktree: &Path,
    args: &[&str],
    index: Option<&Path>,
) -> Result<std::process::Output, String> {
    let mut command = Command::new("git");
    command
        .arg("-c")
        .arg("user.email=niubia@example.com")
        .arg("-c")
        .arg("user.name=Niubia")
        .arg("-c")
        .arg("commit.gpgsign=false")
        .args(args)
        .current_dir(worktree);
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.output().map_err(|err| err.to_string())
}
