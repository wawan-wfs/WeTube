//! FIFO admission under the job-list lock, without a thread per queued item.
pub const LIMIT: usize = 3;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State { Waiting, Running, Ineligible }
pub fn next_ready(jobs: impl IntoIterator<Item=(u64,State)>) -> Option<u64> {
    let mut running=0;
    let mut next:Option<u64>=None;
    for (id,state) in jobs {match state {
        State::Running=>{running+=1;if running>=LIMIT{return None;}},
        State::Waiting=>next=Some(next.map_or(id,|n|n.min(id))),
        State::Ineligible=>{},
    }}
    next
}
pub const ACTIVE_LIMIT:usize=500;
/// Dependency waitlists are bounded independently and are deliberately not
/// persisted: provisioning must be explicitly requested again after a crash.
pub fn may_defer<'a>(keys:impl IntoIterator<Item=(&'a str,&'a str)>,video:&str,format:&str)->bool{
    let mut count=0;
    for (v,f) in keys{count+=1;if v==video&&f==format{return false;}if count>=ACTIVE_LIMIT{return false;}}
    true
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn five_hundred_waiters_bounded() {
        let mut j:Vec<_>=(1..=500).rev().map(|i|(i,State::Waiting)).collect();
        for id in 1..=3 {assert_eq!(next_ready(j.iter().copied()),Some(id));j.iter_mut().find(|x|x.0==id).unwrap().1=State::Running;}
        assert_eq!(next_ready(j.iter().copied()),None);
        j.iter_mut().find(|x|x.0==2).unwrap().1=State::Ineligible;
        assert_eq!(next_ready(j.iter().copied()),Some(4));
    }
    #[test] fn cancelled_and_empty() {assert_eq!(next_ready([]),None);assert_eq!(next_ready([(1,State::Ineligible),(2,State::Waiting),(3,State::Running)]),Some(2));}
    #[test] fn dependency_waitlist_bounds_and_deduplication(){
        assert!(!may_defer([("a","720")],"a","720"));
        assert!(may_defer([("a","720")],"a","1080"));
        assert!(!may_defer(std::iter::repeat_n(("b","audio"),ACTIVE_LIMIT),"a","720"));
        assert!(may_defer(std::iter::repeat_n(("b","audio"),ACTIVE_LIMIT-1),"a","720"));
    }
    #[test] fn fifo_not_storage_order() {assert_eq!(next_ready([(42,State::Waiting),(7,State::Waiting),(2,State::Running),(5,State::Waiting)]),Some(5));}
}

/// A bounded bulk retry plan. Existing queued/running work reserves both slots
/// and identities. Interrupted rows are considered in display/admission order.
/// Identity pairs include format, so different legitimate formats are distinct.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum RetryState { Active, Interrupted, Other }
#[derive(Clone,Copy,Debug)]
pub struct RetryCandidate<'a> {
    pub id:u64, pub video:&'a str, pub format:&'a str,
    pub state:RetryState, pub eligible:bool,
}
#[derive(Debug,Default,PartialEq,Eq)]
pub struct RetryPlan { pub selected:Vec<u64>, pub duplicate:usize, pub invalid:usize, pub capacity:usize }
pub fn plan_interrupted(jobs:&[RetryCandidate<'_>])->RetryPlan {
    use std::collections::HashSet;
    let mut plan=RetryPlan::default();
    let mut keys=HashSet::new();
    let mut active=0usize;
    for j in jobs.iter().filter(|j|j.state==RetryState::Active){
        active=active.saturating_add(1); keys.insert((j.video,j.format));
    }
    for j in jobs.iter().filter(|j|j.state==RetryState::Interrupted){
        if !j.eligible {plan.invalid+=1;continue;}
        if keys.contains(&(j.video,j.format)){plan.duplicate+=1;continue;}
        if active>=ACTIVE_LIMIT {plan.capacity+=1;continue;}
        keys.insert((j.video,j.format)); plan.selected.push(j.id);active+=1;
    }
    plan
}
#[cfg(test)]
mod bulk_tests {
    use super::*;
    fn c<'a>(id:u64,v:&'a str,f:&'a str,state:RetryState,eligible:bool)->RetryCandidate<'a>{RetryCandidate{id,video:v,format:f,state,eligible}}
    #[test] fn active_reservations_and_duplicate_formats(){
        use RetryState::*;
        let plan=plan_interrupted(&[
            c(1,"a","audio",Active,true),c(2,"a","audio",Interrupted,true),
            c(3,"a","720",Interrupted,true),c(4,"a","720",Interrupted,true),
            c(5,"b","audio",Interrupted,false),c(6,"c","audio",Other,true),
        ]);
        assert_eq!(plan,RetryPlan{selected:vec![3],duplicate:2,invalid:1,capacity:0});
    }
    #[test] fn bulk_retry_respects_global_capacity(){
        use RetryState::*;
        let ids:Vec<_>=(0..505).map(|i|format!("video-{i}")).collect();
        let jobs:Vec<_>=ids.iter().enumerate().map(|(i,v)|c(i as u64,v,"audio",if i<499{Active}else{Interrupted},true)).collect();
        let plan=plan_interrupted(&jobs);assert_eq!(plan.selected,vec![499]);assert_eq!(plan.capacity,5);
    }
    #[test] fn fifty_thousand_terminal_rows_do_not_consume_capacity(){
        use RetryState::*;
        let mut jobs=vec![c(0,"old","audio",Other,true);50_000];
        jobs.push(c(50_001,"new","audio",Interrupted,true));
        assert_eq!(plan_interrupted(&jobs).selected,vec![50_001]);
    }
}
