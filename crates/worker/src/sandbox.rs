use boundparse_model::ControlStatus;
use boundparse_policy::CapabilityMatrix;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxAuditReport {
    pub canary_denied: bool,
    pub network_denied: bool,
    pub env_secret_absent: bool,
    pub scratch_writable: bool,
    pub capabilities: CapabilityMatrix,
}

#[derive(Debug)]
pub struct SandboxStatus {
    pub capabilities: CapabilityMatrix,
}

pub fn apply_worker_sandbox(
    scratch_dir: &Path,
    extra_ro_path: Option<&Path>,
) -> Result<SandboxStatus, String> {
    #[cfg(target_os = "linux")]
    {
        apply_linux_sandbox(scratch_dir, extra_ro_path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (scratch_dir, extra_ro_path);
        Ok(SandboxStatus {
            capabilities: CapabilityMatrix::probe_current_host(),
        })
    }
}

#[cfg(target_os = "linux")]
fn apply_linux_sandbox(
    scratch_dir: &Path,
    extra_ro_path: Option<&Path>,
) -> Result<SandboxStatus, String> {
    use landlock::{
        ABI, Access, AccessFs, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreatedAttr,
        RulesetStatus,
    };
    use nix::sched::{CloneFlags, unshare};
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, SeccompRule};
    use std::collections::BTreeMap;

    let mut caps = CapabilityMatrix::probe_current_host();

    // 1. User + Network namespace isolation (unprivileged when kernel permits).
    match unshare(CloneFlags::CLONE_NEWUSER | CloneFlags::CLONE_NEWNET) {
        Ok(()) => {
            caps.network_namespace = ControlStatus::Enforced;
        }
        Err(e) => {
            caps.details
                .push(format!("worker unshare(NEWUSER|NEWNET) unavailable: {e}"));
            caps.network_namespace = ControlStatus::Unavailable;
        }
    }

    // 2. NO_NEW_PRIVS before Landlock/seccomp.
    if let Err(e) = nix::sys::prctl::set_no_new_privs() {
        return Err(format!("prctl(PR_SET_NO_NEW_PRIVS) failed: {e}"));
    }

    // 3. Landlock filesystem confinement: ONLY scratch_dir RW (+ optional read-only input path).
    let abi = ABI::V5;
    let mut ruleset = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .map_err(|e| format!("landlock handle_access: {e}"))?
        .create()
        .map_err(|e| format!("landlock create: {e}"))?;

    let scratch_fd =
        PathFd::new(scratch_dir).map_err(|e| format!("landlock scratch PathFd: {e}"))?;
    ruleset = ruleset
        .add_rule(PathBeneath::new(scratch_fd, AccessFs::from_all(abi)))
        .map_err(|e| format!("landlock scratch rule: {e}"))?;

    if let Some(ro_path) = extra_ro_path {
        let ro_fd = PathFd::new(ro_path).map_err(|e| format!("landlock ro PathFd: {e}"))?;
        ruleset = ruleset
            .add_rule(PathBeneath::new(ro_fd, AccessFs::from_read(abi)))
            .map_err(|e| format!("landlock ro rule: {e}"))?;
    }

    let ll_status = ruleset
        .restrict_self()
        .map_err(|e| format!("landlock restrict_self: {e}"))?;
    caps.filesystem_jail = match ll_status.ruleset {
        RulesetStatus::FullyEnforced | RulesetStatus::PartiallyEnforced => ControlStatus::Enforced,
        RulesetStatus::NotEnforced => ControlStatus::Unavailable,
    };

    // 4. Seccomp-bpf blocking network sockets and execve/mount/ptrace.
    let (arch, blocked_syscalls): (seccompiler::TargetArch, &[i64]) = {
        #[cfg(target_arch = "x86_64")]
        {
            // socket(41), connect(42), accept(43), sendto(44), recvfrom(45),
            // bind(49), listen(50), execve(59), ptrace(101), mount(165), accept4(288), execveat(322)
            (
                seccompiler::TargetArch::x86_64,
                &[41, 42, 43, 44, 45, 49, 50, 59, 101, 165, 288, 322],
            )
        }
        #[cfg(target_arch = "aarch64")]
        {
            // socket(198), bind(200), listen(201), accept(202), connect(203), sendto(206),
            // recvfrom(207), execve(221), ptrace(117), mount(40), accept4(242), execveat(281)
            (
                seccompiler::TargetArch::aarch64,
                &[198, 200, 201, 202, 203, 206, 207, 221, 117, 40, 242, 281],
            )
        }
    };
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    for &nr in blocked_syscalls {
        rules.insert(nr, vec![]);
    }
    let filter = SeccompFilter::new(rules, SeccompAction::Allow, SeccompAction::Errno(1), arch)
        .map_err(|e| format!("seccomp build: {e}"))?;
    let prog: BpfProgram = filter
        .try_into()
        .map_err(|e| format!("seccomp compile: {e:?}"))?;
    seccompiler::apply_filter(&prog).map_err(|e| format!("seccomp apply: {e}"))?;
    caps.syscall_filter = ControlStatus::Enforced;

    Ok(SandboxStatus { capabilities: caps })
}
