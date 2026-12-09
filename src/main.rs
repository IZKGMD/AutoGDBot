#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::{path::Path, sync::Arc, time::{Duration,Instant}};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};
use gdlvl_solver::{Level,Kind,Physics,Point,Status,HZ,worker::{Worker,Snapshot},live::{Feed,Predictor,Observation,Forecast},bot::{SimBot,BotStatus}};

struct App {
    bot:Option<SimBot>,bot_paused:bool,
    feed:Option<Feed>, predictor:Option<Predictor>, observation:Option<(Observation,Instant)>, forecast:Option<Forecast>, submitted:Option<(u64,u32)>, live_at:Instant, horizon:u32,
    level:Arc<Level>, solver:Snapshot, worker:Worker, params:Physics, beam:usize, running:bool,
    speed:usize, zoom:f32, follow:bool, camera:f32, cam_y:f32, show_dead:bool,
    source:String, path:String, message:String, name:String, full:Vec<Point>,
    replaying:bool, replay_tick:f32, last:Instant, rate_at:Instant, rate_checked:u64, rate:f64,
}
impl App {
    fn new(cc:&eframe::CreationContext<'_>)->Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let level=Arc::new(Level::demo());let params=Physics::default();
        let (worker,solver)=Worker::new(level.clone(),params,256);
        Self{bot:None,bot_paused:false,feed:None,predictor:None,observation:None,forecast:None,submitted:None,live_at:Instant::now(),horizon:240,level,solver,worker,params,beam:256,running:false,speed:32,zoom:1.,follow:true,camera:0.,cam_y:0.,show_dead:true,source:String::new(),path:String::new(),message:String::new(),name:"Built-in demo".into(),full:vec![],replaying:false,replay_tick:0.,last:Instant::now(),rate_at:Instant::now(),rate_checked:0,rate:0.}
    }
    fn reset(&mut self) {
        self.bot=None;self.bot_paused=false;
        self.feed=None;self.predictor=None;self.observation=None;self.forecast=None;self.submitted=None;
        (self.worker,self.solver)=Worker::new(self.level.clone(),self.params,self.beam);self.running=false;self.full.clear();self.replaying=false;self.replay_tick=0.;self.camera=0.;self.cam_y=0.;self.rate_checked=0;self.rate=0.;self.rate_at=Instant::now();self.message.clear();
    }
    fn load(&mut self,text:&str,name:&str) {
        match Level::parse(text) { Ok(l)=>{self.level=Arc::new(l);self.name=name.into();self.reset();self.message="Level loaded".into();},Err(e)=>self.message=e }
    }
    fn load_path(&mut self,path:&Path) {
        let r=(||{let m=std::fs::metadata(path).map_err(|e|e.to_string())?;if m.len()>32*1024*1024{return Err("File exceeds 32 MiB".into());}std::fs::read_to_string(path).map_err(|e|e.to_string())})();
        match r {Ok(t)=>self.load(&t,&path.to_string_lossy()),Err(e)=>self.message=e}
    }
    fn request(&mut self,ticks:usize) {
        if let Err(e)=self.worker.request(ticks) {self.running=false;self.message=e;}
    }
    fn poll_worker(&mut self) {
        match self.worker.poll() {
            Ok(Some(u))=>{
                self.solver=u.snapshot;
                if self.solver.status!=Status::Searching {self.running=false;}
                if let Some(route)=u.route {
                    match route {
                        Ok(p)=>{self.full=p;self.message="Replay verified in the approximate simulator".into();},
                        Err(e)=>self.message=format!("Replay failed: {e}"),
                    }
                }
            }
            Ok(None)=>{},
            Err(e)=>{self.running=false;self.message=e;}
        }
    }
    fn start_bot(&mut self){
        self.reset();
        match SimBot::new(self.level.clone(),self.params,self.horizon.max(480),self.beam){
            Ok(bot)=>{self.bot=Some(bot);self.follow=true;},
            Err(e)=>self.message=e,
        }
    }
    fn toggle_live(&mut self) {
        if self.feed.is_some(){self.feed=None;self.predictor=None;self.observation=None;self.forecast=None;self.submitted=None;return;}
        self.reset();
        match Feed::bind(){Ok(feed)=>{self.feed=Some(feed);self.predictor=Some(Predictor::new(self.level.clone()));self.message="Listening for local AGD1 telemetry on UDP 39771".into();},Err(e)=>self.message=e.to_string()}
    }
    fn connect_geode(&mut self){
        match gdlvl_solver::bridge::load_export(){
            Ok((l,hash))=>{
                self.level=Arc::new(l);self.name="Geode exported level".into();self.params.half=15.;self.reset();
                match Feed::bind_with_hash(Some(hash)){
                    Ok(feed)=>{self.feed=Some(feed);self.predictor=Some(Predictor::new(self.level.clone()));self.message="Geode bridge: waiting for matching practice-mode telemetry".into();}
                    Err(e)=>self.message=e.to_string(),
                }
            }
            Err(e)=>self.message=format!("Geode level export: {e}"),
        }
    }
    fn update_live(&mut self) {
        if let Some(o)=self.feed.as_mut().and_then(Feed::poll){
            if self.observation.is_some_and(|(old,_)|old.session!=o.session){self.forecast=None;self.submitted=None;}
            self.observation=Some((o,Instant::now()));
        }
        let Some(p)=&self.predictor else{return;};
        if let Some(f)=p.poll(){
            if self.observation.is_some_and(|(o,at)|o.session==f.anchor.session&&o.tick.saturating_sub(f.anchor.tick)<=60&&at.elapsed()<Duration::from_millis(500)){
                if let Some(feed)=&self.feed{feed.publish(&f,self.level.incomplete());}
            }
            self.forecast=Some(f);
        }
        // Rate-limit re-anchors to 10 Hz; render at independent UI cadence.
        if let Some((o,received))=self.observation {
            if received.elapsed()<Duration::from_millis(500)&&self.live_at.elapsed()>=Duration::from_millis(100)&&self.submitted!=Some((o.session,o.tick)){
                p.submit(o,self.params,self.horizon,self.beam);self.submitted=Some((o.session,o.tick));self.live_at=Instant::now();
            }
        }
    }
    fn export(&mut self) {
        if self.full.is_empty() {return;}
        let mut csv=String::from("tick,time_seconds,x,y,jump_pressed\n");
        let jumps=self.solver.solution.as_deref().unwrap_or(&[]);
        for (i,p) in self.full.iter().enumerate() {
            let j=if jumps.binary_search(&(i as u32)).is_ok(){1}else{0};
            use std::fmt::Write;let _=writeln!(csv,"{i},{:.6},{:.4},{:.4},{j}",i as f64/HZ as f64,p.x,p.y);
        }
        match std::fs::write("solution.csv",csv) {Ok(())=>self.message="Saved solution.csv in the working directory".into(),Err(e)=>self.message=e.to_string()}
    }
}
impl eframe::App for App {
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame) {
        let now=Instant::now();let dt=now.duration_since(self.last).as_secs_f32().min(0.1);self.last=now;
        let dropped=ctx.input(|i|i.raw.dropped_files.clone());
        for f in dropped {if let Some(path)=f.path {self.load_path(&path);} else if let Some(bytes)=f.bytes {match std::str::from_utf8(&bytes) {Ok(t)=>self.load(t,&f.name),Err(e)=>self.message=e.to_string()}}}
        self.poll_worker();
        self.update_live();
        if !self.bot_paused {if let Some(bot)=&mut self.bot {bot.update(dt);}}
        if self.running && !self.worker.pending() {self.request(self.speed);}
        if self.rate_at.elapsed()>=Duration::from_millis(500) {
            self.rate=self.solver.checked.saturating_sub(self.rate_checked) as f64/self.rate_at.elapsed().as_secs_f64();self.rate_checked=self.solver.checked;self.rate_at=Instant::now();
        }
        if self.replaying {self.replay_tick=(self.replay_tick+dt*HZ as f32).min(self.full.len().saturating_sub(1) as f32);if self.replay_tick>=self.full.len().saturating_sub(1) as f32 {self.replaying=false;}}
        egui::TopBottomPanel::top("top").show(ctx,|ui| {
            ui.horizontal(|ui|{ui.heading("GDLVL / TRACE LAB");ui.label("v0.5  ·  Geode bridge");ui.separator();ui.label(&self.name);});
        });
        egui::SidePanel::left("controls").resizable(true).default_width(290.).show(ctx,|ui|{
            egui::ScrollArea::vertical().show(ui,|ui|{
                ui.heading("Auto Bot / local TAS");
                ui.horizontal(|ui|{
                    if ui.button("Start bot").clicked(){self.start_bot();}
                    if ui.add_enabled(self.bot.is_some(),egui::Button::new(if self.bot_paused{"Resume"}else{"Pause"})).clicked(){self.bot_paused=!self.bot_paused;}
                    if ui.add_enabled(self.bot.is_some(),egui::Button::new("Stop")).clicked(){self.reset();}
                });
                if let Some(b)=&self.bot {
                    ui.label(format!("{:?} | tick {} | {:.1}%",b.status,b.observation.tick,(100.*b.observation.body.p.x/self.level.finish).clamp(0.,100.)));
                    ui.label(format!("Replans {} | jumps {} | divergences {}",b.replans,b.jumps.len(),b.divergence));
                    if let Some(p)=&b.plan {ui.label(format!("Verified model lookahead: {} ticks",p.remaining(b.observation.tick)));}
                    if !b.message.is_empty(){ui.label(&b.message);}
                    ui.label("Local simulator; waits if no verified input is available.");
                }
                ui.separator();
                ui.heading("Live Forecast (experimental)");
                if ui.button("Connect Geode / load exported level").clicked(){self.connect_geode();}
                ui.label("GD 2.2091 / Geode 6, practice mode, approximate Cube traces.");
                if ui.button(if self.feed.is_some(){"Stop live feed"}else{"Listen on localhost :39771"}).clicked(){self.toggle_live();}
                ui.add(egui::Slider::new(&mut self.horizon,60..=1200).text("lookahead ticks"));
                if let Some((o,at))=self.observation {
                    ui.label(format!("Observed tick {} | x {:.1} | age {} ms",o.tick,o.body.p.x,at.elapsed().as_millis()));
                    if at.elapsed()>=Duration::from_millis(500){ui.colored_label(Color32::YELLOW,"Telemetry stale");}
                    if let Some(f)=&self.forecast{ui.label(format!("Forecast from {}: +{} ticks | {} ms | {}",f.anchor.tick,f.snapshot.tick-f.anchor.tick,f.elapsed.as_millis(),if f.complete{"batch done"}else{"searching"}));}
                } else if self.feed.is_some(){ui.label("Awaiting AGD1 packets (Cube only)");}
                ui.separator();
                ui.heading("Solver");
                ui.horizontal(|ui|{
                    let can=self.bot.is_none() && self.feed.is_none() && self.solver.status==Status::Searching;
                    if ui.add_enabled(can,egui::Button::new(if self.running{"Pause"}else{"Run"})).clicked(){self.running=!self.running;}
                    if ui.add_enabled(can && !self.running && !self.worker.pending(),egui::Button::new("Step")).clicked(){self.request(1);}
                    if ui.button("Reset").clicked(){self.reset();}
                });
                ui.add(egui::Slider::new(&mut self.speed,1..=512).logarithmic(true).text("ticks / worker batch"));
                let mut changed=false;
                ui.add_enabled_ui(!self.running && self.bot.is_none(),|ui|{
                    changed|=ui.add(egui::Slider::new(&mut self.beam,32..=1024).logarithmic(true).text("beam width")).changed();
                    ui.collapsing("Physics calibration",|ui|{
                        changed|=ui.add(egui::Slider::new(&mut self.params.speed,200.0..=500.0).text("speed")).changed();
                        changed|=ui.add(egui::Slider::new(&mut self.params.gravity,1000.0..=4000.0).text("gravity")).changed();
                        changed|=ui.add(egui::Slider::new(&mut self.params.jump,350.0..=850.0).text("jump velocity")).changed();
                        changed|=ui.add(egui::Slider::new(&mut self.params.half,6.0..=15.0).text("cube half-size")).changed();
                        if ui.button("Default physics").clicked(){self.params=Physics::default();changed=true;}
                    });
                });
                if changed {self.reset();}
                ui.separator();
                let status=match self.solver.status {Status::Searching if self.running=>"SEARCHING",Status::Searching if self.worker.pending()=>"FINISHING BATCH",Status::Searching=>"PAUSED",Status::Found=>"MODEL ROUTE FOUND",Status::Exhausted=>"NO ROUTE IN SEARCH",Status::Limit=>"TICK LIMIT"};
                ui.colored_label(if self.solver.status==Status::Found {Color32::LIGHT_GREEN}else{Color32::LIGHT_BLUE},status);
                let progress=(self.solver.x()/self.level.finish).clamp(0.,1.);
                ui.add(egui::ProgressBar::new(progress).show_percentage());
                egui::Grid::new("stats").striped(true).show(ui,|ui|{
                    ui.label("Physics tick");ui.label(self.solver.tick.to_string());ui.end_row();
                    ui.label("Simulated time");ui.label(format!("{:.2} s",self.solver.tick as f32/HZ as f32));ui.end_row();
                    ui.label("Live states");ui.label(self.solver.live_count.to_string());ui.end_row();
                    ui.label("Evaluated");ui.label(self.solver.checked.to_string());ui.end_row();
                    ui.label("Collisions");ui.label(self.solver.crashes.to_string());ui.end_row();
                    ui.label("Merged / pruned");ui.label(self.solver.pruned.to_string());ui.end_row();
                    ui.label("States / sec");ui.label(format!("{:.0}",self.rate));ui.end_row();
                    ui.label("Objects");ui.label(self.level.objects.len().to_string());ui.end_row();
                });
                if let Some(jumps)=&self.solver.solution {ui.label(format!("Jump inputs: {}",jumps.len()));}
                ui.separator();ui.heading("View");
                ui.checkbox(&mut self.follow,"Follow search / replay");ui.checkbox(&mut self.show_dead,"Show collision traces");
                ui.add(egui::Slider::new(&mut self.zoom,0.12..=4.0).logarithmic(true).text("zoom"));
                if ui.button("Fit level").clicked(){self.follow=false;self.camera=0.;self.cam_y=0.;self.zoom=(ctx.screen_rect().width().max(350.)-330.).max(100.)/self.level.finish;self.zoom=self.zoom.clamp(0.001,4.);}
                if ui.add_enabled(!self.full.is_empty(),egui::Button::new("Play verified model route")).clicked(){self.replay_tick=0.;self.replaying=true;self.follow=true;}
                if !self.full.is_empty(){let end=self.full.len().saturating_sub(1) as f32;ui.add(egui::Slider::new(&mut self.replay_tick,0.0..=end).text("replay tick"));if ui.button("Export solution.csv").clicked(){self.export();}}
                ui.separator();ui.heading("Import level");
                ui.label("Drop a text file, paste a raw level string or compressed base64 string.");
                ui.text_edit_singleline(&mut self.path);
                if ui.button("Load file path").clicked(){let p=self.path.trim().to_owned();self.load_path(Path::new(&p));}
                ui.add(egui::TextEdit::multiline(&mut self.source).desired_rows(3).hint_text("kA2,0;1,8,2,210,3,15; ..."));
                if ui.button("Load pasted string").clicked(){let t=std::mem::take(&mut self.source);self.load(&t,"Pasted level");self.source=t;}
                if ui.button("Load demo").clicked(){self.level=Arc::new(Level::demo());self.name="Built-in demo".into();self.reset();}
                if self.level.incomplete(){ui.colored_label(Color32::YELLOW,"PARTIAL LEVEL MODEL — route is not proof of playability.");
                    for w in self.level.warnings.iter().take(12){ui.label(w);}
                    for (id,count) in self.level.unknown.iter().take(24){ui.label(format!("Unsupported ID {id}: {count}"));}
                }
                if !self.message.is_empty(){ui.label(&self.message);}
                ui.label("Drag canvas to pan; wheel to zoom. Approximate physics, not a game client.");
            });
        });
        egui::CentralPanel::default().show(ctx,|ui|{
            let (response,painter)=ui.allocate_painter(ui.available_size(),egui::Sense::drag());let rect=response.rect;
            if response.dragged(){let delta=ctx.input(|i|i.pointer.delta());self.follow=false;self.camera-=delta.x/self.zoom;self.cam_y+=delta.y/self.zoom;}
            if response.hovered(){let scroll=ctx.input(|i|i.smooth_scroll_delta.y);if scroll!=0.{self.zoom=(self.zoom*(scroll*0.002).exp()).clamp(0.001,4.);}}
            let shown=self.full.get(self.replay_tick as usize).copied();
            if self.follow {let x=if let Some(b)=&self.bot {b.observation.body.p.x}else if let Some((o,_))=self.observation {o.body.p.x}else if self.replaying {shown.map(|p|p.x).unwrap_or(self.solver.x())}else{self.solver.x()};self.camera=(x-rect.width()*0.37/self.zoom).max(-35.);}
            let z=self.zoom;let ground=rect.bottom()-rect.height()*0.25+self.cam_y*z;
            let project=|p:Point|Pos2::new(rect.left()+(p.x-self.camera)*z,ground-p.y*z);
            let left=self.camera;let right=left+rect.width()/z;
            painter.rect_filled(rect,0.,Color32::from_rgb(12,17,29));
            let mut spacing=30.;while spacing*z<12.{spacing*=2.;}
            let start=(left/spacing).floor() as i32;let end=(right/spacing).ceil() as i32;
            for i in start..=end {let x=project(Point{x:i as f32*spacing,y:0.}).x;painter.line_segment([Pos2::new(x,rect.top()),Pos2::new(x,rect.bottom())],Stroke::new(1.,Color32::from_rgb(26,35,51)));}
            let lo=((ground-rect.bottom())/z/spacing).floor() as i32;let hi=((ground-rect.top())/z/spacing).ceil() as i32;
            for i in lo..=hi {let y=ground-i as f32*spacing*z;painter.line_segment([Pos2::new(rect.left(),y),Pos2::new(rect.right(),y)],Stroke::new(1.,Color32::from_rgb(26,35,51)));}
            if ground<rect.bottom(){painter.rect_filled(Rect::from_min_max(Pos2::new(rect.left(),ground.max(rect.top())),rect.right_bottom()),0.,Color32::from_rgb(28,38,53));}
            painter.line_segment([Pos2::new(rect.left(),ground),Pos2::new(rect.right(),ground)],Stroke::new(2.,Color32::from_rgb(92,112,139)));
            for o in self.level.nearby(left,right) {
                let p=project(o.p);let size=30.*o.scale*z;
                match o.kind {
                    Kind::Block=>{let r=Rect::from_center_size(p,Vec2::splat(size));painter.rect_filled(r,2.,Color32::from_rgb(64,83,115));painter.rect_stroke(r,2.,Stroke::new(1.,Color32::from_rgb(148,179,223)),StrokeKind::Inside);},
                    Kind::Spike=>{painter.add(egui::Shape::convex_polygon(o.triangle().into_iter().map(project).collect(),Color32::from_rgb(153,64,76),Stroke::new(1.,Color32::from_rgb(255,132,142))));},
                    Kind::Unsupported=>{painter.circle_stroke(p,6.*z.max(0.5),Stroke::new(1.,Color32::YELLOW));if z>0.6{painter.text(p,egui::Align2::CENTER_CENTER,o.id,egui::FontId::monospace(9.),Color32::YELLOW);}},
                }
            }
            let draw=|points:Vec<Pos2>,stroke:Stroke|{if points.len()>1{painter.add(egui::Shape::line(points,stroke));}};
            if self.show_dead {for t in &self.solver.dead {draw(t.iter().map(|&p|project(p)).collect(),Stroke::new(1.,Color32::from_rgba_unmultiplied(255,77,91,55)));if let Some(p)=t.back(){painter.circle_filled(project(*p),2.,Color32::from_rgba_unmultiplied(255,85,97,135));}}}
            let stride=(self.solver.frontier.len()/32).max(1);
            for c in self.solver.frontier.iter().step_by(stride).take(32){draw(c.trail.iter().map(|&p|project(p)).collect(),Stroke::new(1.,Color32::from_rgba_unmultiplied(68,181,255,90)));painter.circle_filled(project(c.body.p),1.8,Color32::LIGHT_BLUE);}
            if !self.full.is_empty(){let lo=self.full.partition_point(|p|p.x<left-10.);let hi=self.full.partition_point(|p|p.x<=right+10.);draw(self.full[lo.saturating_sub(1)..(hi+1).min(self.full.len())].iter().map(|&p|project(p)).collect(),Stroke::new(2.5,Color32::from_rgb(87,240,161)));if let Some(jumps)=&self.solver.solution{for &j in jumps {if let Some(p)=self.full.get(j as usize){if p.x>=left&&p.x<=right{painter.circle_filled(project(*p),3.5,Color32::GOLD);}}}}}
            if let Some(f)=&self.forecast {
                let fresh=self.observation.is_some_and(|(o,at)|o.session==f.anchor.session&&o.tick.saturating_sub(f.anchor.tick)<=60&&at.elapsed()<Duration::from_millis(500));
                for c in &f.snapshot.frontier {
                    draw(c.trail.iter().map(|&p|project(p)).collect(),Stroke::new(1.5,if fresh{Color32::from_rgba_unmultiplied(90,240,240,150)}else{Color32::from_rgba_unmultiplied(150,150,150,70)}));
                }
                if self.show_dead {for t in &f.snapshot.dead {draw(t.iter().map(|&p|project(p)).collect(),Stroke::new(1.,Color32::from_rgba_unmultiplied(255,77,91,55)));}}
            }
            if let Some(b)=&self.bot{
                if let Some(f)=&b.forecast {
                    for c in &f.snapshot.frontier {draw(c.trail.iter().map(|&p|project(p)).collect(),Stroke::new(1.,Color32::from_rgba_unmultiplied(68,181,255,90)));}
                    if self.show_dead {for t in &f.snapshot.dead {draw(t.iter().map(|&p|project(p)).collect(),Stroke::new(1.,Color32::from_rgba_unmultiplied(255,77,91,55)));}}
                }
                if let Some(p)=&b.plan{
                    let start=b.observation.tick.saturating_sub(p.start) as usize;
                    draw(p.states.iter().skip(start).map(|s|project(s.p)).collect(),Stroke::new(2.,Color32::LIGHT_GREEN));
                    for &j in &p.jumps {if j>=b.observation.tick {if let Some(s)=p.states.get((j-p.start) as usize){painter.circle_filled(project(s.p),3.,Color32::GOLD);}}}
                }
                draw(b.history.iter().map(|&p|project(p)).collect(),Stroke::new(2.,Color32::from_rgb(180,120,255)));
            }
            let player=if let Some(b)=&self.bot {Some(b.observation.body.p)}else if let Some((o,_))=self.observation{Some(o.body.p)}else if self.replaying || !self.full.is_empty(){shown}else{self.solver.frontier.first().map(|c|c.body.p)};
            if let Some(p)=player{let r=Rect::from_center_size(project(p),Vec2::splat(self.solver.physics.half*2.*z));painter.rect_filled(r,2.,Color32::from_rgb(77,204,220));painter.rect_stroke(r,2.,Stroke::new(1.,Color32::WHITE),StrokeKind::Inside);}
            let fx=project(Point{x:self.level.finish,y:0.}).x;painter.line_segment([Pos2::new(fx,rect.top()),Pos2::new(fx,rect.bottom())],Stroke::new(2.,Color32::LIGHT_GREEN));
            painter.text(rect.left_top()+Vec2::new(12.,10.),egui::Align2::LEFT_TOP,"BLUE candidate   RED collision   GREEN verified model route   GOLD jump   PURPLE driven",egui::FontId::monospace(12.),Color32::LIGHT_GRAY);
        });
        if self.running || self.replaying || self.worker.pending() || self.feed.is_some() || self.bot.as_ref().is_some_and(|b|!self.bot_paused && !matches!(b.status,BotStatus::Finished|BotStatus::Stalled)) {ctx.request_repaint_after(Duration::from_millis(8));}
    }
}
fn main()->eframe::Result<()> {
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1280.,760.]).with_min_inner_size([800.,500.]),..Default::default()};
    eframe::run_native("GDLVL Solver",options,Box::new(|cc|Ok(Box::new(App::new(cc)))))
}
