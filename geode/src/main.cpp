// Native in-process Geode mod. Normal and practice; all game access on the game thread.
#include <Geode/Geode.hpp>
#include <Geode/modify/PlayLayer.hpp>
#include <Geode/modify/GJBaseGameLayer.hpp>
#include "solver.hpp"
#include <condition_variable>
#include <mutex>
#include <optional>
#include <thread>
#include <memory>
#include <cstdio>
#include <fstream>
#include <filesystem>
using namespace geode::prelude;
namespace {
constexpr int traceTag=0x41474254,hudTag=0x41474255;
struct Job {agd::World world;agd::Physics ph;agd::Body body;uint64_t session;uint32_t tick;uint64_t generation;std::optional<agd::Seed> seed;};
struct Worker {
    std::mutex mutex;std::condition_variable cv;std::optional<Job> job;
    std::optional<agd::Forecast> result;std::atomic<uint64_t> gen{0};bool stop=false,busy=false;std::thread thread;
    Worker():thread([this]{
        while(true){
            Job j;
            {std::unique_lock lock(mutex);cv.wait(lock,[&]{return stop||job.has_value();});if(stop)return;j=std::move(*job);job.reset();}
            const unsigned horizon=j.seed?agd::lookaheadTicks-agd::prefixTicks:agd::lookaheadTicks;
            auto f=agd::solve(j.world,j.ph,j.body,j.session,j.tick,horizon,256,60,&gen,j.generation);
            const bool valid=!j.seed||agd::prepend_seed(f,*j.seed);
            {std::lock_guard lock(mutex);busy=false;if(valid&&!stop&&gen.load()==j.generation)result=std::move(f);}
        }
    }){}
    ~Worker(){{std::lock_guard lock(mutex);stop=true;++gen;job.reset();}cv.notify_one();thread.join();}
    bool idle(){std::lock_guard lock(mutex);return !busy&&!job&&!result;}
    bool submit(Job j){std::lock_guard lock(mutex);if(busy||job||result)return false;j.generation=++gen;busy=true;job=std::move(j);cv.notify_one();return true;}
    void clear(){std::lock_guard lock(mutex);++gen;if(job){job.reset();busy=false;}result.reset();}
    std::optional<agd::Forecast> poll(){std::lock_guard lock(mutex);auto f=std::move(result);result.reset();return f;}
};
struct Session {
    std::unique_ptr<Worker> worker;
    std::optional<agd::Forecast> forecast;
    std::optional<agd::Forecast> plan;
    bool held=false;unsigned jumps=0,divergences=0,preplans=0;uint32_t lastRequest=0;
    std::ofstream telemetry;
    uint64_t id=0;uint32_t tick=0;
    bool previous=false,partial=false;
    float lastX=0,lastY=0,dx=1.29825044f;
    agd::Body observed;
    void reset(){if(worker)worker->clear();forecast.reset();plan.reset();++id;tick=0;previous=false;partial=false;dx=1.29825044f;jumps=0;divergences=0;preplans=0;lastRequest=0;}
    void close(){reset();worker.reset();telemetry.close();}
} session;
bool active(GJBaseGameLayer* l){
    auto* pl=PlayLayer::get();
    if(!pl||static_cast<GJBaseGameLayer*>(pl)!=l||!Mod::get()->getSettingValue<bool>("enabled"))return false;
    auto* p=l->m_player1;
    return p&&!p->m_isDead&&!p->m_isLocked&&!p->m_isUpsideDown&&!l->m_gameState.m_isDualMode&&p->m_vehicleSize>.9f&&
        !p->m_isShip&&!p->m_isBall&&!p->m_isBird&&!p->m_isDart&&!p->m_isRobot&&!p->m_isSpider&&!p->m_isSwing;
}
agd::World collect(GJBaseGameLayer* l,float x,float dx){
    agd::World w;auto* objects=l->m_objects;if(!objects){w.partial=true;return w;}
    // Snapshot only the current forward window; no Cocos objects are passed to the worker.
    for(unsigned i=0;i<objects->count();++i){
        auto* o=static_cast<GameObject*>(objects->objectAtIndex(i));if(!o||o->m_isGroupDisabled)continue;
        int type=static_cast<int>(o->m_objectType);
        if(type==7)continue; // decoration
        const int id=o->m_objectID;
        if(type==20 && ((id>=22&&id<=33)||id==899||id==900||id==901))continue; // known color/visual controls
        const float ox=o->getPositionX();
        if(ox<x-180.f||ox>x+std::max(600.f,dx*(agd::lookaheadTicks+20.f)+180.f))continue;
        if(type!=0&&type!=2&&type!=47){w.partial=true;auto r=o->getObjectRect();if(ox>=x-15.f)w.limit=std::min(w.limit,r.origin.x);continue;}
        auto r=o->getObjectRect();
        if(r.size.width<=0||r.size.height<=0)continue;
        // Stereo Madness's standard spike: the visual 30-unit envelope is
        // a conservative supplement to the engine's smaller collision rect.
        if(id==8&&type==2){
            const float oy=o->getPositionY();
            w.boxes.push_back({std::min(r.origin.x,ox-15.f),std::min(r.origin.y,oy-15.f),
                std::max(r.origin.x+r.size.width,ox+15.f),std::max(r.origin.y+r.size.height,oy+15.f),true});
        }else w.boxes.push_back({r.origin.x,r.origin.y,r.origin.x+r.size.width,r.origin.y+r.size.height,type!=0});
        if(w.boxes.size()>=4096){w.partial=true;break;}
    }
    return w;
}
void releaseBotButton(GJBaseGameLayer* l){
    if(session.held){session.held=false;l->handleButton(false,1,true);}
}
void sample(GJBaseGameLayer* l,float dt){
    if(!active(l)){releaseBotButton(l);if(session.previous)session.reset();return;}
    auto* p=l->m_player1;float x=p->getPositionX(),y=p->getPositionY();
    if(!std::isfinite(x)||!std::isfinite(y)){releaseBotButton(l);session.reset();return;}
    if(session.previous){
        float delta=x-session.lastX;
        if(delta<-.01f||delta>10.f){releaseBotButton(l);session.reset();}
        else if(delta>.001f)session.dx=std::abs(delta-agd::normalDx)<.005f?agd::normalDx:delta;
    }
    const float rawVy=static_cast<float>(p->m_yVelocity);
    const bool grounded=p->m_isOnGround;
    const float measuredDy=session.previous?y-session.lastY:0.f;
    session.observed={{x,y},grounded?0.f:rawVy*agd::velocityScale,grounded};
    session.lastX=x;session.lastY=y;session.previous=true;
    if(!session.worker)session.worker=std::make_unique<Worker>();
    // Invalidate an incompatible old plan BEFORE considering the new result.
    // Previously a longer, divergent plan could reject a usable shorter one.
    if(session.plan){
        auto a=agd::action(*session.plan,session.id,session.tick,session.observed);
        if(a==agd::Action::Diverged||a==agd::Action::Wait){
            if(a==agd::Action::Diverged)++session.divergences;
            session.plan.reset();
        }
    }
    if(auto f=session.worker->poll();f&&f->session==session.id){
        if(agd::align_candidate(*f,session.id,session.tick,session.observed,12)){
            if(!session.plan||agd::replace_plan(*session.plan,*f,session.tick,session.observed.ground))
                session.plan=*f;
        }
        session.forecast=std::move(f);
    }
    if(!session.plan&&session.forecast&&agd::align_candidate(*session.forecast,session.id,session.tick,session.observed,12))
        session.plan=*session.forecast;
    const bool drive=Mod::get()->getSettingValue<bool>("autoplay");
    auto action=session.plan?agd::action(*session.plan,session.id,session.tick,session.observed):agd::Action::Wait;
    if(action==agd::Action::Diverged||action==agd::Action::Wait){if(action==agd::Action::Diverged)++session.divergences;session.plan.reset();}
    const bool jump=drive&&action==agd::Action::Jump&&p->m_isOnGround;
    // One-tick pulse, always release on next tick. No action without an aligned plan.
    if(session.held)releaseBotButton(l);
    if(jump){l->handleButton(true,1,true);session.held=true;++session.jumps;}
    // Keep an in-flight forecast alive: the old 12-tick cancellation
    // policy could starve the solver when frames were fast.
    const unsigned remaining=session.plan?session.plan->anchor+session.plan->depth-session.tick:0;
    const unsigned interval=remaining>360?48u:12u;
    if(session.worker->idle()&&(session.tick==0||session.tick-session.lastRequest>=interval)){
        auto world=collect(l,x,session.dx);session.partial=world.partial;
        agd::Physics ph;ph.dx=session.dx;
        Job job{std::move(world),ph,session.observed,session.id,session.tick,0,std::nullopt};
        agd::Seed seed;
        if(drive&&session.plan&&remaining>agd::prefixTicks+24&&
           agd::make_seed(*session.plan,session.tick,agd::prefixTicks,seed)){
            job.tick=seed.anchor+static_cast<uint32_t>(seed.prefix.inputs.size());
            job.body=seed.prefix.states.back();
            job.seed=std::move(seed);
        }
        const bool future=job.seed.has_value();
        if(session.worker->submit(std::move(job))){
            session.lastRequest=session.tick;if(future)++session.preplans;
        }
    }
    if(Mod::get()->getSettingValue<bool>("diagnostics")&&session.tick<72000){
        if(!session.telemetry.is_open()){
            session.telemetry.open(std::filesystem::temp_directory_path()/"autogdbot-stereo-trace.csv",std::ios::trunc);
            if(session.telemetry)session.telemetry<<"session,tick,dt,x,y,raw_vy,delta_y,ground,jump,decision,divergences,plan_anchor,plan_depth,expected_x,expected_y,expected_vy,expected_ground\n";
        }
        if(session.telemetry){
            session.telemetry<<session.id<<','<<session.tick<<','<<dt<<','<<x<<','<<y<<','<<rawVy<<','<<measuredDy<<','<<grounded<<','<<jump<<','<<static_cast<int>(action)<<','<<session.divergences;
            if(session.plan&&session.tick>=session.plan->anchor&&!session.plan->paths.empty()){
                const auto& path=session.plan->paths.front().states;
                size_t index=session.tick-session.plan->anchor;
                if(index<path.size()){
                    const auto& expected=path[index];
                    session.telemetry<<','<<session.plan->anchor<<','<<session.plan->depth<<','<<expected.p.x<<','<<expected.p.y<<','<<expected.vy<<','<<expected.ground;
                }else session.telemetry<<",,,,,,";
            }else session.telemetry<<",,,,,,";
            session.telemetry<<'\n';
            if(session.tick%60==0||jump||action==agd::Action::Diverged)session.telemetry.flush();
        }
    }
    ++session.tick;
}
void render(GJBaseGameLayer* l){
    auto* p=l->m_player1;if(!p||!p->getParent())return;
    auto* parent=p->getParent();
    auto* node=static_cast<CCDrawNode*>(parent->getChildByTag(traceTag));if(node)node->clear();
    auto* pl=PlayLayer::get();if(!pl)return;
    auto* label=static_cast<CCLabelBMFont*>(pl->getChildByTag(hudTag));
    if(!Mod::get()->getSettingValue<bool>("enabled")){if(label)label->setVisible(false);return;}
    if(!label){
        label=CCLabelBMFont::create("AutoGDBot","bigFont.fnt");label->setScale(.23f);label->setAnchorPoint({0,1});
        auto size=CCDirector::sharedDirector()->getWinSize();label->setPosition({8,size.height-24});pl->addChild(label,1000,hudTag);
    }
    label->setVisible(true);
    if(!active(l)){label->setString(p->m_isDead?"AutoGDBot | collision":"AutoGDBot | unsupported mode");return;}
    if(!session.plan&&(!session.forecast||session.forecast->session!=session.id||session.tick-session.forecast->anchor>72)){label->setString("AutoGDBot | calculating...");return;}
    const auto& f=session.plan?*session.plan:*session.forecast;char text[200];
    std::snprintf(text,sizeof(text),"AGD v0.7.6 | %s | +%u ticks | jumps %u | drift %u | ahead %u",Mod::get()->getSettingValue<bool>("autoplay")?(pl->m_isPracticeMode?"TAS PRACTICE":"TAS NORMAL"):"TRACE",f.anchor+f.depth>session.tick?f.anchor+f.depth-session.tick:0,session.jumps,session.divergences,session.preplans);
    label->setString(text);
    if(!node){node=CCDrawNode::create();parent->addChild(node,1000,traceTag);}
    for(size_t j=0;j<std::min<size_t>(1,f.paths.size());++j){
        const auto& path=f.paths[j].states;
        const auto color=f.partial?ccColor4F{1.f,.75f,.25f,.9f}:ccColor4F{.3f,1.f,.55f,.95f};
        if(path.empty())continue;
        const auto it=std::lower_bound(path.begin(),path.end(),p->getPositionX(),[](const agd::Body& b,float x){return b.p.x<x;});
        if(it==path.end())continue;
        const size_t start=static_cast<size_t>(it-path.begin());
        if(std::abs(path[start].p.x-p->getPositionX())>3.f||std::abs(path[start].p.y-p->getPositionY())>4.f)continue;
        CCPoint prev{p->getPositionX(),p->getPositionY()};
        for(size_t i=std::max<size_t>(1,start);i<path.size();++i){
            CCPoint next{path[i].p.x,path[i].p.y};
            node->drawSegment(prev,next,.65f,color);prev=next;
            if(f.paths[j].inputs[i-1])node->drawDot({path[i-1].p.x,path[i-1].p.y},2.1f,{1.f,.85f,.25f,1.f});
        }
    }
}
}
class $modify(AGDPlayLayer,PlayLayer){
    bool init(GJGameLevel* level,bool dontCreateObjects){
        if(!PlayLayer::init(level,dontCreateObjects))return false;
        session.reset();return true;
    }
    void resetLevel(){releaseBotButton(this);if(session.telemetry)session.telemetry.flush();session.reset();PlayLayer::resetLevel();}
    void onExit(){releaseBotButton(this);session.close();PlayLayer::onExit();}
};
class $modify(AGDGameLayer,GJBaseGameLayer){
    void processCommands(float dt,bool half,bool last){
        if(static_cast<GJBaseGameLayer*>(PlayLayer::get())==this)sample(this,dt);
        GJBaseGameLayer::processCommands(dt,half,last);
    }
    void update(float dt){
        GJBaseGameLayer::update(dt);
        if(static_cast<GJBaseGameLayer*>(PlayLayer::get())==this)render(this);
    }
};
