#include "../geode/src/solver.hpp"
#include <cassert>
#include <iostream>
int main(){
    using namespace agd;
    Physics p;Body b;
    World empty;Body next;
    assert(step(empty,p,b,false,next));assert(next.ground&&next.p.y==105.f);
    assert(step(empty,p,b,true,next));assert(!next.ground&&next.p.y>105.f);
    World w;w.boxes.push_back({145,90,160,120,true});
    auto f=solve(w,p,b,7,0,180,512,10000);
    assert(f.depth==180&&!f.paths.empty());
    auto& path=f.paths.front();assert(path.states.size()==181&&path.inputs.size()==180);
    for(size_t i=0;i<path.inputs.size();++i){assert(step(w,p,path.states[i],path.inputs[i],next));assert(compatible(next,path.states[i+1]));}
    World wall;wall.boxes.push_back({40,90,60,1000,true});
    auto blocked=solve(wall,p,b,1,0,120,128,10000);assert(blocked.depth<120);
    std::atomic<uint64_t> gen{2};auto canceled=solve(empty,p,b,1,0,100,64,1000,&gen,1);assert(canceled.depth==0);
    // Action timeline and refusal on drift or wrong attempt.
    assert(action(f,7,0,b)==(path.inputs[0]?Action::Jump:Action::Coast));
    assert(action(f,8,0,b)==Action::Wait);
    auto drift=b;drift.p.y+=8.f;assert(action(f,7,0,drift)==Action::Diverged);
    assert(action(f,7,180,path.states.back())==Action::Wait);
    World portal;portal.partial=true;portal.limit=120;
    auto limited=solve(portal,p,b,1,0,180,128,10000);
    assert(limited.depth<180);
    assert(limited.paths.front().states.back().p.x+p.half<portal.limit);
    assert(std::find(path.inputs.begin(),path.inputs.end(),1)!=path.inputs.end());
    // Regression: a normal spike must be approached with a positive takeoff buffer.
    World spike;spike.boxes.push_back({145,90,175,120,true});
    auto safe=solve(spike,p,b,3,0,220,512,10000);
    assert(safe.depth==220);
    auto& sp=safe.paths.front();
    auto first=std::find(sp.inputs.begin(),sp.inputs.end(),uint8_t(1));
    assert(first!=sp.inputs.end());
    auto at=static_cast<size_t>(first-sp.inputs.begin());
    assert(sp.states[at].p.x<=115.f);
    // Replanning regression: a longer route may not postpone an imminent press.
    Forecast old;old.session=3;old.anchor=0;old.depth=100;old.paths.resize(1);old.paths[0].inputs.resize(100);old.paths[0].inputs[30]=1;
    Forecast fresh=old;fresh.depth=120;fresh.paths[0].inputs.resize(120);fresh.paths[0].inputs[30]=0;fresh.paths[0].inputs[40]=1;
    assert(!replace_plan(old,fresh,20,true));
    fresh.paths[0].inputs[25]=1;assert(replace_plan(old,fresh,20,true));
    assert(!replace_plan(old,fresh,20,false));
    // Recorded Stereo Madness jump, attempts 21 and 23: ticks 382..390.
    // Measured y is rounded to 0.001 in the original CSV.
    const float ys[]={107.467f,109.885f,112.255f,114.576f,116.848f,119.072f,121.248f,123.374f};
    const float vs[]={2.4669f,2.4183f,2.3697f,2.3211f,2.2725f,2.2239f,2.1753f,2.1267f};
    Body live{{495.931f,105.f},0.f,true};
    for(size_t i=0;i<8;++i){
        assert(step(empty,p,live,i==0,next));assert(!next.ground);
        assert(std::abs(next.p.y-ys[i])<.001f);
        assert(std::abs(next.vy-vs[i])<.00001f);
        assert(std::abs(next.p.x-(495.931f+(i+1)*normalDx))<.001f);
        live=next;
    }
    // A landing on the final sliver of a platform is not reliable.
    World platform;platform.boxes.push_back({100,90,130,150,false});
    Body grazing{{143.f,166.f},-2.f,false};
    assert(step(platform,p,grazing,false,next)==false || !next.ground);
    Body centered{{115.f,166.f},-2.f,false};
    assert(step(platform,p,centered,false,next));assert(next.ground&&next.p.y==165.f);
    // Airborne alternative can recover when the first candidate has drifted.
    Forecast alt;alt.session=9;alt.anchor=10;alt.depth=2;
    Path invalid;invalid.states={{{0,105},0,true},{{1.3f,105},0,true}};invalid.inputs={0,0};
    Path valid=invalid;valid.states[1]={{1.3f,115.f},1.f,false};
    alt.paths={invalid,valid};
    assert(action(alt,9,11,valid.states[1])==Action::Diverged);
    assert(align_candidate(alt,9,11,valid.states[1]));
    assert(action(alt,9,11,valid.states[1])==Action::Coast);
    assert(!align_candidate(alt,9,11,valid.states[1],2));
    // Long-horizon result and exact prefix stitching.
    auto longRoute=solve(empty,p,b,11,0,lookaheadTicks,64,10000);
    assert(longRoute.depth==lookaheadTicks);
    Seed seed;
    assert(make_seed(longRoute,20,prefixTicks,seed));
    auto future=solve(empty,p,seed.prefix.states.back(),11,20+prefixTicks,300,64,10000);
    auto wrong=future;wrong.session=12;assert(!prepend_seed(wrong,seed));
    assert(prepend_seed(future,seed));assert(future.anchor==20&&future.depth==396);
    assert(future.paths.front().inputs.size()==396&&future.paths.front().states.size()==397);
    for(size_t i=0;i<future.paths.front().inputs.size();++i){
        auto& q=future.paths.front();
        assert(step(empty,p,q.states[i],q.inputs[i],next));
        assert(compatible(next,q.states[i+1]));
    }
    assert(action(future,11,20,seed.prefix.states.front())==Action::Coast);
    // Wide world with distant objects must produce the same opening route.
    World distant=w;distant.boxes.push_back({-1000,90,-990,120,true});distant.boxes.push_back({5000,90,5030,120,true});
    auto sliced=solve(distant,p,b,7,0,180,512,10000);
    assert(sliced.depth==f.depth&&sliced.paths.front().inputs==f.paths.front().inputs);
    std::cout<<"Native solver tests passed (including predictive prefix and long horizon)\n";
}
