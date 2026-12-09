//! Closed-loop Cube TAS controller. It drives only the local simulation.
//! The plan API can be used by a future tick-synchronous game adapter.
use std::{sync::Arc,collections::VecDeque};
use crate::{Body,Level,Physics,Point,HZ,step,live::{Observation,Forecast,Predictor}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Decision { Coast, Jump, Wait, Diverged }
pub struct Plan {
    session:u64,
    pub start:u32,
    pub end:u32,
    pub jumps:Vec<u32>,
    pub states:Vec<Body>,
}
impl Plan {
    pub fn from_inputs(level:&Level,physics:Physics,anchor:Observation,end:u32,jumps:&[u32])->Result<Self,String> {
        if level.incomplete(){return Err("Unsupported level objects or settings".into());}
        let span=end.checked_sub(anchor.tick).ok_or("End before anchor")?;
        if span==0 || span>1200 || jumps.windows(2).any(|w|w[0]>=w[1]) || jumps.iter().any(|&t|t<anchor.tick||t>=end){
            return Err("Invalid plan tick range or input sequence".into());
        }
        let mut b=anchor.body;
        if !b.p.x.is_finite()||!b.p.y.is_finite()||!b.vy.is_finite(){return Err("Nonfinite anchor".into());}
        let mut states=Vec::with_capacity(span as usize+1);states.push(b);
        for tick in anchor.tick..end {
            let jump=jumps.binary_search(&tick).is_ok();
            if jump&&!b.grounded{return Err(format!("Invalid jump at {tick}"));}
            b=step(level,physics,b,jump).map_err(|_|format!("Model collision at {tick}"))?;
            states.push(b);
        }
        Ok(Self{session:anchor.session,start:anchor.tick,end,jumps:jumps.to_vec(),states})
    }
    pub fn from_forecast(level:&Level,physics:Physics,f:&Forecast)->Result<Self,String>{
        if !f.complete{return Err("Forecast is not finished".into());}
        let c=f.snapshot.frontier.first().ok_or("No surviving model route")?;
        let p=Self::from_inputs(level,physics,f.anchor,f.snapshot.tick,c.jumps.as_slice())?;
        let last=p.states.last().unwrap();
        if !matches_body(*last,c.body){return Err("Forecast replay mismatch".into());}
        Ok(p)
    }
    pub fn decision(&self,obs:Observation)->Decision{
        if obs.session!=self.session||obs.tick<self.start||obs.tick>=self.end{return Decision::Wait;}
        let expected=self.states[(obs.tick-self.start) as usize];
        if !matches_body(expected,obs.body){return Decision::Diverged;}
        if self.jumps.binary_search(&obs.tick).is_ok(){Decision::Jump}else{Decision::Coast}
    }
    pub fn remaining(&self,tick:u32)->u32{self.end.saturating_sub(tick)}
}
fn matches_body(a:Body,b:Body)->bool {
    (a.p.x-b.p.x).abs()<=0.05&&(a.p.y-b.p.y).abs()<=0.05&&(a.vy-b.vy).abs()<=0.5&&a.grounded==b.grounded
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BotStatus { Planning, Driving, Finished, Stalled }
pub struct SimBot {
    level:Arc<Level>,physics:Physics,predictor:Predictor,
    pub observation:Observation,pub plan:Option<Plan>,pub forecast:Option<Forecast>,
    pub history:VecDeque<Point>,pub jumps:Vec<u32>,
    pub status:BotStatus,pub replans:u32,pub divergence:u32,pub message:String,
    pending:bool,horizon:u32,width:usize,accumulator:f32,
}
impl SimBot {
    pub fn new(level:Arc<Level>,physics:Physics,horizon:u32,width:usize)->Result<Self,String>{
        if level.incomplete(){return Err("Bot requires a fully supported Cube level".into());}
        let b=Body::start(physics);
        let mut s=Self{predictor:Predictor::new(level.clone()),level,physics,
            observation:Observation{session:1,tick:0,body:b},plan:None,forecast:None,
            history:VecDeque::from([b.p]),jumps:vec![],status:BotStatus::Planning,replans:0,divergence:0,
            message:String::new(),pending:false,horizon:horizon.clamp(240,1200),width:width.clamp(32,4096),accumulator:0.};
        s.request();Ok(s)
    }
    fn request(&mut self){
        if self.pending{return;}
        self.predictor.submit(self.observation,self.physics,self.horizon,self.width);
        self.pending=true;self.replans+=1;
    }
    fn poll(&mut self){
        let Some(f)=self.predictor.poll() else{return;};
        if f.complete {
            self.pending=false;
            match Plan::from_forecast(&self.level,self.physics,&f){
                Ok(p) if matches!(p.decision(self.observation),Decision::Coast|Decision::Jump)=>{
                    // A newer prediction must match the current state before replacing the old plan.
                    self.plan=Some(p);self.message.clear();
                }
                Ok(_)=>{self.divergence+=1;self.message="New plan diverged; keeping compatible prefix".into();}
                Err(e)=>{self.message=e;}
            }
        }
        self.forecast=Some(f);
    }
    pub fn update(&mut self,dt:f32){
        if matches!(self.status,BotStatus::Finished|BotStatus::Stalled){return;}
        self.poll();
        self.accumulator=(self.accumulator+dt.clamp(0.,0.1)*HZ as f32).min(24.);
        let steps=self.accumulator.floor() as u32;
        self.accumulator-=steps as f32;
        for _ in 0..steps{
            if self.observation.body.p.x>=self.level.finish{self.status=BotStatus::Finished;return;}
            if self.observation.tick>=HZ*600{self.status=BotStatus::Stalled;self.message="Simulation tick limit".into();return;}
            let action=self.plan.as_ref().map(|p|p.decision(self.observation)).unwrap_or(Decision::Wait);
            match action{
                Decision::Jump|Decision::Coast=>{
                    self.status=BotStatus::Driving;
                    let jump=action==Decision::Jump;
                    match step(&self.level,self.physics,self.observation.body,jump){
                        Ok(b)=>{
                            if jump{self.jumps.push(self.observation.tick);}
                            self.observation.tick+=1;self.observation.body=b;
                            if self.history.len()>=4096{self.history.pop_front();}
                            self.history.push_back(b.p);
                            if b.p.x>=self.level.finish{self.status=BotStatus::Finished;return;}
                        }
                        Err(_)=>{self.status=BotStatus::Stalled;self.message="Unexpected simulator collision".into();return;}
                    }
                }
                Decision::Diverged=>{
                    self.divergence+=1;self.plan=None;self.status=BotStatus::Planning;self.request();return;
                }
                Decision::Wait=>{
                    self.status=BotStatus::Planning;
                    // If the current anchor failed, never execute a blind action.
                    if !self.pending && self.forecast.as_ref().is_some_and(|f|f.complete&&f.anchor.tick==self.observation.tick){
                        self.status=BotStatus::Stalled;return;
                    }
                    self.request();return;
                }
            }
            if self.plan.as_ref().is_none_or(|p|p.remaining(self.observation.tick)<=self.horizon/2){self.request();}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Solver,Status};
    use std::{time::{Duration,Instant},thread};
    fn make_plan()->(Level,Physics,Observation,Plan){
        let l=Level::parse("1,8,2,150,3,15;").unwrap();let ph=Physics::default();
        let o=Observation{session:9,tick:100,body:Body::start(ph)};
        let p=Plan::from_inputs(&l,ph,o,340,&[165]).unwrap();(l,ph,o,p)
    }
    #[test] fn rejects_unverified_or_wrong_session(){
        let (l,ph,mut o,p)=make_plan();
        assert_eq!(p.decision(o),Decision::Coast);
        o.body.p.y+=2.;assert_eq!(p.decision(o),Decision::Diverged);
        o.session+=1;assert_eq!(p.decision(o),Decision::Wait);
        assert!(Plan::from_inputs(&l,ph,o,340,&[]).is_err());
    }
    #[test] fn verified_absolute_input_ticks(){
        let (_,_,mut o,p)=make_plan();
        o.tick=165;o.body=p.states[65];assert_eq!(p.decision(o),Decision::Jump);
        o.tick=p.end;assert_eq!(p.decision(o),Decision::Wait);
    }
    #[test] fn anchored_search_plan_replays(){
        let l=Level::demo();let ph=Physics::default();let o=Observation{session:1,tick:500,body:Body::start(ph)};
        let mut s=Solver::from_anchor(ph,512,o.tick,o.body,true);
        for _ in 0..240{if s.status==Status::Searching{s.advance(&l);}}
        let p=Plan::from_inputs(&l,ph,o,s.tick,s.frontier.first().unwrap().jumps.as_slice()).unwrap();
        assert!(p.end>p.start);
        assert!(matches_body(*p.states.last().unwrap(),s.frontier[0].body));
    }
    #[test] fn closed_loop_cube_completes(){
        let l=Arc::new(Level::parse("1,8,2,150,3,15;").unwrap());
        let mut bot=SimBot::new(l.clone(),Physics::default(),480,256).unwrap();
        let deadline=Instant::now()+Duration::from_secs(30);
        while !matches!(bot.status,BotStatus::Finished|BotStatus::Stalled){
            assert!(Instant::now()<deadline);bot.update(0.1);thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(bot.status,BotStatus::Finished,"{}",bot.message);
        assert!(bot.observation.body.p.x>=l.finish);assert!(!bot.jumps.is_empty());
    }
    #[test] fn unsupported_level_cannot_arm(){
        assert!(SimBot::new(Arc::new(Level::parse("1,13,2,100,3,15;").unwrap()),Physics::default(),240,256).is_err());
    }
}
