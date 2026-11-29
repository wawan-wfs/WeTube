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
