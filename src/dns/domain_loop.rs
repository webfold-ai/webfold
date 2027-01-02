//! Domain acquisition cycle reducer for the existing durable workflow executor.
//! No second scheduler, scanner, database, HTTP route, or timer implementation.
//! A durable adapter must atomically fence/ack a lease, commit artifacts and
//! eligible discovered candidates, and schedule the returned continuation.
use super::discovery::{Candidate, DnsOutcome};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage { Dns, Website, Readiness, Reconcile, Publish }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultKind {
    Dns(DnsOutcome),
    WebsiteCaptured,
    WebsiteAbsent,
    ReadinessMeasured,
    Reconciled,
    Published,
    Retryable,
    PolicyDenied,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lease {
    pub domain_ref: String,
    pub cycle: u64,
    pub stage: Stage,
    pub generation: u64,
    pub expires_at: u64,
    pub attempt: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Evidence {
    pub domain_ref: String,
    pub cycle: u64,
    pub stage: Stage,
    pub generation: u64,
    pub artifact_ref: String,
    pub sha256: String,
    pub observed_at: u64,
    pub result: ResultKind,
    /// Captured/rights-checked candidates only, never speculative ownership.
    pub feedback: Vec<Candidate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Next {
    Stage { stage: Stage, at: u64 },
    Retry { stage: Stage, at: u64 },
    Refresh { at: u64 },
    Review,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoopError { StaleLease, InvalidEvidence, InvalidStageResult, Budget, Store, Executor }

const MAX_FEEDBACK: usize = 256;
const MAX_RETRIES: u8 = 5;
const DAY: u64 = 86400;
fn id(s: &str) -> bool {
    !s.is_empty() && s.len()<=128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b==b'-' || b==b'_')
}
fn digest(s: &str) -> bool {
    s.len()==64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Exact artifact/lease binding and explicit error handling. A rejected query
/// or unclassified empty DNS response is never recorded as NXDOMAIN.
pub fn continuation(lease: &Lease, e: &Evidence, now: u64) -> Result<Next, LoopError> {
    if lease.expires_at<=now || lease.cycle!=e.cycle || lease.generation!=e.generation
        || lease.stage!=e.stage || lease.domain_ref!=e.domain_ref {
        return Err(LoopError::StaleLease);
    }
    if !id(&lease.domain_ref) || !id(&e.artifact_ref) || !digest(&e.sha256) || e.observed_at==0 || e.observed_at>now {
        return Err(LoopError::InvalidEvidence);
    }
    if e.feedback.len()>MAX_FEEDBACK { return Err(LoopError::Budget); }
    if !e.feedback.is_empty() && !matches!(e.result,ResultKind::WebsiteCaptured|ResultKind::Reconciled) {
        return Err(LoopError::InvalidStageResult);
    }
    let next_stage=|stage| Ok(Next::Stage {stage,at:now});
    let retry=|| {
        if lease.attempt>=MAX_RETRIES { Ok(Next::Review) }
        else {
            let delay=300u64.saturating_mul(1u64<<lease.attempt);
            Ok(Next::Retry {stage:lease.stage,at:now.saturating_add(delay)})
        }
    };
    match (lease.stage,e.result) {
        (_,ResultKind::PolicyDenied)=>Ok(Next::Review),
        (_,ResultKind::Retryable)=>retry(),
        (Stage::Dns,ResultKind::Dns(DnsOutcome::Answer))=>next_stage(Stage::Website),
        (Stage::Dns,ResultKind::Dns(DnsOutcome::NxDomain))=>next_stage(Stage::Publish),
        (Stage::Dns,ResultKind::Dns(DnsOutcome::NoData|DnsOutcome::NoRecordsUnclassified))=>next_stage(Stage::Website),
        (Stage::Dns,ResultKind::Dns(_))=>retry(),
        (Stage::Website,ResultKind::WebsiteCaptured)=>next_stage(Stage::Readiness),
        (Stage::Website,ResultKind::WebsiteAbsent)=>next_stage(Stage::Reconcile),
        (Stage::Readiness,ResultKind::ReadinessMeasured)=>next_stage(Stage::Reconcile),
        (Stage::Reconcile,ResultKind::Reconciled)=>next_stage(Stage::Publish),
        (Stage::Publish,ResultKind::Published)=>Ok(Next::Refresh {at:now.saturating_add(7*DAY)}),
        _=>Err(LoopError::InvalidStageResult),
    }
}

/// Implement on IotaDB's workflow/receipt adapter, not a new queue.
/// claim must obtain a durable, exclusive, generation-fenced lease.
/// commit must verify the actual stored artifact and current lease, deduplicate
/// feedback by canonical domain+source observation, then atomically write
/// evidence + acknowledgement + continuation. False = stale/replayed lease.
/// No partial publication is permitted.
pub trait DurableDomainWorkflow {
    fn claim(&mut self, now: u64) -> Result<Option<Lease>,LoopError>;
    fn commit(&mut self, lease:&Lease,evidence:&Evidence,next:&Next,now:u64)->Result<bool,LoopError>;
}

/// Adapter over existing Webfold DNS, guarded capture, readiness/SEO scanner,
/// ABR+ASIC identity reconciliation and the existing corpus/explorer projection.
/// Execute must return a receipt for a retained, independently verified artifact.
/// It must enforce its own stage deadline and source/target policy. No direct
/// scanning or storage is provided by this trait.
pub trait DomainStageExecutor {
    fn execute(&mut self,lease:&Lease)->Result<Evidence,LoopError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step { Idle, Committed, Stale }

/// One bounded unit of work; the existing fleet scheduler invokes it repeatedly.
/// Failed execution leaves the lease unacknowledged for durable retry/recovery.
pub fn run_one(
    workflow:&mut impl DurableDomainWorkflow,
    executor:&mut impl DomainStageExecutor,
    clock:impl Fn()->u64,
)->Result<Step,LoopError>{
    let Some(lease)=workflow.claim(clock())? else {return Ok(Step::Idle)};
    let evidence=executor.execute(&lease)?;
    let now=clock();
    let next=continuation(&lease,&evidence,now)?;
    if workflow.commit(&lease,&evidence,&next,now)? {Ok(Step::Committed)}
    else {Ok(Step::Stale)}
}

/// Existing executable and argv contract for the fleet activity adapter. The
/// worker supplies an independently resolved hostname and private attempt output
/// path; it must validate the lease's domain binding, enforce a subprocess
/// deadline/resource limits, and verify the artifact before acknowledging.
/// No shell interpolation or directory selection is driven by remote input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeActivity {
    pub executable: &'static str,
    pub args: Vec<String>,
}

pub fn native_scan_command(stage:Stage,host:&str,artifact_path:&str)->Result<NativeActivity,LoopError>{
    let host=super::discovery::canonical_host(host).map_err(|_|LoopError::InvalidEvidence)?;
    if artifact_path.is_empty() || artifact_path.starts_with('-') || artifact_path.contains('\0') {
        return Err(LoopError::InvalidEvidence);
    }
    let url=format!("https://{host}/");
    let (executable,args)=match stage {
        Stage::Dns=>("webfold",vec!["dns".into(),host,"--format".into(),"json".into(),
            "--concurrency".into(),"1".into(),"--no-smtp".into(),"--no-mta-sts-policy".into(),
            "--out".into(),artifact_path.into()]),
        Stage::Website=>("webfold",vec!["capture".into(),url,"-o".into(),artifact_path.into(),
            "--backend".into(),"native".into()]),
        Stage::Readiness=>("webfold-seo",vec!["seo-audit".into(),url,"--max-pages".into(),"1".into(),
            "--max-render-pages".into(),"1".into(),"--json".into(),"--out".into(),artifact_path.into()]),
        _=>return Err(LoopError::InvalidStageResult),
    };
    Ok(NativeActivity{executable,args})
}

/// Native companion to the existing fleet Readiness activity. The same private,
/// generation-fenced attempt directory must be passed to publication after
/// the durable workflow verifies the retained receipt. Never schedule a second
/// crawler for the same domain/day, and never forward public request parameters
/// to these operator-controlled arguments.
pub fn native_accessibility_command(
    lease: &Lease, host: &str, attempt_dir: &str, retry_run: Option<&str>,
) -> Result<NativeActivity, LoopError> {
    let exact = super::discovery::canonical_host(host).map_err(|_| LoopError::InvalidEvidence)?;
    if exact != host || !attempt_dir.starts_with('/') || attempt_dir.contains('\0')
        || attempt_dir.split('/').any(|p| matches!(p, "." | "..")) || attempt_dir == "/" {
        return Err(LoopError::InvalidEvidence);
    }
    let mut args = vec!["monitor".into(),
        "--host".into(), exact, "--binary".into(), "/usr/local/bin/webfold-seo".into(),
        "--state-dir".into(), attempt_dir.into()];
    match (lease.stage, retry_run) {
        (Stage::Readiness, None) => {},
        (Stage::Publish, Some(run)) if run.len() == 36
            && run.bytes().enumerate().all(|(i,b)| if [8,13,18,23].contains(&i) { b == b'-' }
                else { b.is_ascii_digit() || (b'a'..=b'f').contains(&b) }) => {
            args.extend(["--publish".into(),"--retry-run".into(),run.into()]);
        },
        _ => return Err(LoopError::InvalidStageResult),
    }
    Ok(NativeActivity{executable:"/usr/local/bin/webfold-a11y",args})
}

#[cfg(test)]
mod tests{
    use super::*;
    fn lease(stage:Stage)->Lease {Lease{domain_ref:"domain".into(),cycle:1,stage,generation:2,expires_at:200,attempt:0}}
    fn evidence(l:&Lease,result:ResultKind)->Evidence {Evidence{domain_ref:l.domain_ref.clone(),cycle:l.cycle,
        stage:l.stage,generation:l.generation,artifact_ref:"artifact".into(),sha256:"a".repeat(64),observed_at:90,result,feedback:vec![]}}
    #[test]
    fn complete_cycle_and_refresh(){
        let mut l=lease(Stage::Dns);
        for (result,expected) in [
            (ResultKind::Dns(DnsOutcome::Answer),Stage::Website),
            (ResultKind::WebsiteCaptured,Stage::Readiness),
            (ResultKind::ReadinessMeasured,Stage::Reconcile),
            (ResultKind::Reconciled,Stage::Publish)]{
            assert_eq!(continuation(&l,&evidence(&l,result),100),Ok(Next::Stage{stage:expected,at:100}));
            l.stage=expected;
        }
        assert_eq!(continuation(&l,&evidence(&l,ResultKind::Published),100),Ok(Next::Refresh{at:100+7*DAY}));
    }
    #[test]
    fn temporary_dns_failure_retries_not_absent(){
        let mut l=lease(Stage::Dns);
        assert_eq!(continuation(&l,&evidence(&l,ResultKind::Dns(DnsOutcome::Timeout)),100),Ok(Next::Retry{stage:Stage::Dns,at:400}));
        assert_eq!(continuation(&l,&evidence(&l,ResultKind::Dns(DnsOutcome::NoRecordsUnclassified)),100),Ok(Next::Stage{stage:Stage::Website,at:100}));
        l.attempt=MAX_RETRIES;
        assert_eq!(continuation(&l,&evidence(&l,ResultKind::Dns(DnsOutcome::Timeout)),100),Ok(Next::Review));
    }
    #[test]
    fn stale_or_wrong_stage_never_acknowledges(){
        let l=lease(Stage::Dns);
        let mut e=evidence(&l,ResultKind::Dns(DnsOutcome::Answer));e.generation=1;
        assert_eq!(continuation(&l,&e,100),Err(LoopError::StaleLease));
        let e=evidence(&l,ResultKind::Published);
        assert_eq!(continuation(&l,&e,100),Err(LoopError::InvalidStageResult));
        assert_eq!(continuation(&l,&e,200),Err(LoopError::StaleLease));
    }
    #[test]
    fn commands_reuse_existing_tools_without_smtp_or_script_post(){
        let dns=native_scan_command(Stage::Dns,"sample.com.au","/private/attempt.json").unwrap();
        assert_eq!(dns.executable,"webfold");
        assert!(dns.args.contains(&"--no-smtp".to_string()));
        let seo=native_scan_command(Stage::Readiness,"sample.com.au","/private/audit.json").unwrap();
        assert_eq!(seo.executable,"webfold-seo");
        assert!(!seo.args.contains(&"--allow-script-post".to_string()));
        assert!(native_scan_command(Stage::Dns,"https://sample.com.au","/private/attempt.json").is_err());
        assert!(native_scan_command(Stage::Publish,"sample.com.au","/private/attempt.json").is_err());
    }
    #[test]
    fn accessibility_activity_is_fenced_by_stage_and_preserves_attempt_path(){
        let l=lease(Stage::Readiness);
        let run="11111111-2222-3333-4444-555555555555";
        let path="/private/attempt-1";
        let scan=native_accessibility_command(&l,"sample.com.au",path,None).unwrap();
        assert_eq!(scan.executable,"/usr/local/bin/webfold-a11y");
        assert_eq!(scan.args.first().map(String::as_str),Some("monitor"));
        assert!(scan.args.contains(&"/usr/local/bin/webfold-seo".to_string()));
        assert!(scan.args.contains(&path.to_string()));
        assert!(!scan.args.contains(&"--publish".to_string()));
        assert!(native_accessibility_command(&l,"sample.com.au",path,Some(run)).is_err());
        assert!(native_accessibility_command(&l,"sample.com.au","/private/../escape",None).is_err());
        let p=lease(Stage::Publish);
        let publish=native_accessibility_command(&p,"sample.com.au",path,Some(run)).unwrap();
        assert!(publish.args.contains(&"--publish".to_string()));
        assert!(publish.args.contains(&run.to_string()));
        assert!(native_accessibility_command(&p,"sample.com.au",path,None).is_err());
        assert!(native_accessibility_command(&p,"sample.com.au",path,Some("bad-run")).is_err());
    }
    struct Store { lease:Option<Lease>, commits:u32, stale:bool }
    impl DurableDomainWorkflow for Store{
        fn claim(&mut self,_:u64)->Result<Option<Lease>,LoopError>{Ok(self.lease.clone())}
        fn commit(&mut self,_:&Lease,_:&Evidence,_:&Next,_:u64)->Result<bool,LoopError>{
            if self.stale {return Ok(false)} self.commits+=1; self.lease=None; Ok(true)
        }
    }
    struct Executor;
    impl DomainStageExecutor for Executor{
        fn execute(&mut self,l:&Lease)->Result<Evidence,LoopError>{Ok(evidence(l,ResultKind::Dns(DnsOutcome::Answer)))}
    }
    #[test]
    fn runner_ack_idle_and_fenced_store(){
        let mut s=Store{lease:Some(lease(Stage::Dns)),commits:0,stale:true};
        assert_eq!(run_one(&mut s,&mut Executor,||100),Ok(Step::Stale));assert_eq!(s.commits,0);
        s.stale=false;
        assert_eq!(run_one(&mut s,&mut Executor,||100),Ok(Step::Committed));assert_eq!(s.commits,1);
        assert_eq!(run_one(&mut s,&mut Executor,||100),Ok(Step::Idle));
    }
}


