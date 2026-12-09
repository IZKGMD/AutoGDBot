// Native in-process Geode mod. Practice only; all game access on the game thread.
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
using namespace geode::prelude;
namespace {
constexpr int traceTag=0x41474254,hudTag=0x41474255;
struct Job {agd::World world;agd::Physics ph;agd::Body body;uint64_t session;uint32_t tick;uint64_t generation;};
struct Worker {
    std::mutex mutex;std::condition_variable cv;std::optional<Job> job;
    std::optional<agd::Forecast> result;std::atomic<uint64_t> gen{0};bool stop=false;std::thread thread;
    Worker():thread([this]{
        while(true){
            Job j;
            {std::unique_lock lock(mutex);cv.wait(lock,[&]{return stop||job.has_value();});if(stop)return;j=std::move(*job);job.reset();}
            auto f=agd::solve(j.world,j.ph,j.body,j.session,j.tick,240,192,30,&gen,j.generation);
            {std::lock_guard lock(mutex);if(!stop&&gen.load()==j.generation)result=std::move(f);}
        }
    }){}
    ~Worker(){{std::lock_guard lock(mutex);stop=true;++gen;job.reset();}cv.notify_one();thread.join();}
    void submit(Job j){std::lock_guard lock(mutex);j.generation=++gen;job=std::move(j);cv.notify_one();}
    void clear(){std::lock_guard lock(mutex);++gen;job.reset();result.reset();}
    std::optional<agd::Forecast> poll(){std::lock_guard lock(mutex);auto f=std::move(result);result.reset();return f;}
};
struct Session {
    std::unique_ptr<Worker> worker;
    std::optional<agd::Forecast> forecast;
    uint64_t id=0;uint32_t tick=0;
    bool previous=false,partial=false;
    float lastX=0,lastY=0,dx=1.3f;
    agd::Body observed;
    void reset(){if(worker)worker->clear();forecast.reset();++id;tick=0;previous=false;partial=false;dx=1.3f;}
    void close(){reset();worker.reset();}
} session;
bool active(GJBaseGameLayer* l){
    auto* pl=PlayLayer::get();
    if(!pl||static_cast<GJBaseGameLayer*>(pl)!=l||!pl->m_isPracticeMode||!Mod::get()->getSettingValue<bool>("enabled"))return false;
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
        const float ox=o->getPositionX();
        if(ox<x-180.f||ox>x+std::max(600.f,dx*250.f+180.f))continue;
        if(type!=0&&type!=2&&type!=47){w.partial=true;continue;}
        auto r=o->getObjectRect();
        if(r.size.width<=0||r.size.height<=0)continue;
        w.boxes.push_back({r.origin.x,r.origin.y,r.origin.x+r.size.width,r.origin.y+r.size.height,type!=0});
        if(w.boxes.size()>=4096){w.partial=true;break;}
    }
    return w;
}
void sample(GJBaseGameLayer* l){
    if(!active(l)){if(session.previous)session.reset();return;}
    auto* p=l->m_player1;float x=p->getPositionX(),y=p->getPositionY();
    if(!std::isfinite(x)||!std::isfinite(y)){session.reset();return;}
    if(session.previous){
        float delta=x-session.lastX;
        if(delta<-.01f||delta>10.f){session.reset();}
        else if(delta>.001f)session.dx=delta;
    }
    session.observed={{x,y},p->m_isOnGround?0.f:(session.previous?y-session.lastY:0.f),p->m_isOnGround};
    session.lastX=x;session.lastY=y;session.previous=true;
    if(!session.worker)session.worker=std::make_unique<Worker>();
    if(auto f=session.worker->poll();f&&f->session==session.id)session.forecast=std::move(f);
    if(session.tick%24==0){
        auto world=collect(l,x,session.dx);session.partial=world.partial;
        agd::Physics ph;ph.dx=session.dx;
        session.worker->submit({std::move(world),ph,session.observed,session.id,session.tick,0});
    }
    ++session.tick;
}
void render(GJBaseGameLayer* l){
    auto* p=l->m_player1;if(!p||!p->getParent())return;
    auto* parent=p->getParent();
    auto* node=static_cast<CCDrawNode*>(parent->getChildByTag(traceTag));if(node)node->clear();
    auto* pl=PlayLayer::get();if(!pl)return;
    auto* label=static_cast<CCLabelBMFont*>(pl->getChildByTag(hudTag));
    if(!Mod::get()->getSettingValue<bool>("enabled")||!pl->m_isPracticeMode){if(label)label->setVisible(false);return;}
    if(!label){
        label=CCLabelBMFont::create("AutoGDBot","bigFont.fnt");label->setScale(.28f);label->setAnchorPoint({0,1});
        auto size=CCDirector::sharedDirector()->getWinSize();label->setPosition({8,size.height-8});pl->addChild(label,1000,hudTag);
    }
    label->setVisible(true);
    if(!active(l)){label->setString("AutoGDBot | unsupported mode");return;}
    if(!session.forecast||session.forecast->session!=session.id||session.tick-session.forecast->anchor>72){label->setString("AutoGDBot | calculating...");return;}
    const auto& f=*session.forecast;char text[160];
    std::snprintf(text,sizeof(text),"AutoGDBot | %u ticks | %u states | %s",f.depth,f.checked,f.partial?"PARTIAL":"MODEL");
    label->setString(text);
    if(!node){node=CCDrawNode::create();parent->addChild(node,1000,traceTag);}
    for(size_t j=0;j<f.paths.size();++j){
        const auto& path=f.paths[j].states;
        auto color=f.partial?ccColor4F{1.f,.7f,.2f,.55f}:j==0?ccColor4F{.3f,1.f,.5f,.9f}:ccColor4F{.2f,.8f,1.f,.45f};
        for(size_t i=1;i<path.size();++i){
            if(path[i].p.x<p->getPositionX()-3.f)continue;
            node->drawSegment({path[i-1].p.x,path[i-1].p.y},{path[i].p.x,path[i].p.y},j==0?1.1f:.6f,color);
        }
    }
}
}
class $modify(AGDPlayLayer,PlayLayer){
    bool init(GJGameLevel* level,bool dontCreateObjects){
        if(!PlayLayer::init(level,dontCreateObjects))return false;
        session.reset();return true;
    }
    void resetLevel(){session.reset();PlayLayer::resetLevel();}
    void onExit(){session.close();PlayLayer::onExit();}
};
class $modify(AGDGameLayer,GJBaseGameLayer){
    void processCommands(float dt,bool half,bool last){
        if(static_cast<GJBaseGameLayer*>(PlayLayer::get())==this)sample(this);
        GJBaseGameLayer::processCommands(dt,half,last);
    }
    void update(float dt){
        GJBaseGameLayer::update(dt);
        if(static_cast<GJBaseGameLayer*>(PlayLayer::get())==this)render(this);
    }
};
