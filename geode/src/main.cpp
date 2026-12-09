// Windows-only, read-only telemetry. No button injection, no progression hooks.
#include <winsock2.h>
#include <ws2tcpip.h>
#include <Geode/Geode.hpp>
#include <Geode/modify/PlayLayer.hpp>
#include <Geode/modify/GJBaseGameLayer.hpp>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <cstdio>
#include <algorithm>
#include <array>
#include <vector>
using namespace geode::prelude;
namespace {
using Clock=std::chrono::steady_clock;
constexpr int tag=0x41474254;
struct Bridge {
    SOCKET sock=INVALID_SOCKET;
    bool wsa=false;
    uint64_t hash=0,session=0;
    uint32_t tick=0,lastAnchor=0;
    bool exported=false,previous=false,partial=false;
    float lastY=0;
    Clock::time_point lastPacket{};
    std::vector<std::vector<CCPoint>> paths;
    ~Bridge(){close();}
    void close(){
        if(sock!=INVALID_SOCKET){closesocket(sock);sock=INVALID_SOCKET;}
        if(wsa){WSACleanup();wsa=false;}
    }
    bool open(){
        if(sock!=INVALID_SOCKET)return true;
        WSADATA data{};if(WSAStartup(MAKEWORD(2,2),&data)!=0)return false;wsa=true;
        sock=socket(AF_INET,SOCK_DGRAM,IPPROTO_UDP);
        if(sock==INVALID_SOCKET){close();return false;}
        sockaddr_in a{};a.sin_family=AF_INET;a.sin_addr.s_addr=htonl(INADDR_LOOPBACK);a.sin_port=htons(39772);
        u_long mode=1;
        if(bind(sock,reinterpret_cast<sockaddr*>(&a),sizeof(a))!=0||ioctlsocket(sock,FIONBIO,&mode)!=0){close();return false;}
        return true;
    }
    void reset(){
        const auto now=std::chrono::duration_cast<std::chrono::microseconds>(std::chrono::system_clock::now().time_since_epoch()).count();
        session=std::max(session+1,static_cast<uint64_t>(now));
        tick=0;lastAnchor=0;previous=false;paths.clear();lastPacket={};
    }
    bool exportLevel(GJGameLevel* level){
        exported=false;reset();if(!level)return false;
        // First version targets custom/editor levels whose serialized data is present.
        const std::string raw=level->m_levelString;
        if(raw.empty()||raw.size()>32*1024*1024)return false;
        hash=0xcbf29ce484222325ULL;
        for(unsigned char c:raw)hash=(hash^c)*0x100000001b3ULL;
        try{
            auto path=std::filesystem::temp_directory_path()/"autogdbot-level.txt";
            auto tmp=path;tmp+=".tmp";
            {std::ofstream f(tmp,std::ios::binary|std::ios::trunc);f.write(raw.data(),raw.size());if(!f)return false;}
            std::error_code ec;std::filesystem::remove(path,ec);std::filesystem::rename(tmp,path);
            exported=true;log::info("AutoGDBot exported {}",path.string());
        }catch(const std::exception& e){log::warn("AutoGDBot export: {}",e.what());}
        return exported;
    }
    void send(PlayerObject* p){
        if(!open())return;
        const float y=p->getPositionY();
        // Finite difference in world units/sec; calibration against GD is pending.
        const float vy=p->m_isOnGround?0.f:(previous?(y-lastY)*240.f:0.f);
        previous=true;lastY=y;
        char buf[192];
        int n=std::snprintf(buf,sizeof(buf),"AGD2,%llu,%llu,%u,%.6f,%.6f,%.6f,%d",
            static_cast<unsigned long long>(hash),static_cast<unsigned long long>(session),tick,
            p->getPositionX(),y-90.f,vy,p->m_isOnGround?1:0);
        sockaddr_in to{};to.sin_family=AF_INET;to.sin_addr.s_addr=htonl(INADDR_LOOPBACK);to.sin_port=htons(39771);
        if(n>0&&n<static_cast<int>(sizeof(buf)))sendto(sock,buf,n,0,reinterpret_cast<sockaddr*>(&to),sizeof(to));
        ++tick;
    }
    void receive(){
        if(sock==INVALID_SOCKET)return;
        for(int i=0;i<32;++i){
            std::array<char,4096> buf{};sockaddr_in from{};int flen=sizeof(from);
            int n=recvfrom(sock,buf.data(),static_cast<int>(buf.size()),0,reinterpret_cast<sockaddr*>(&from),&flen);
            if(n<0)break;
            if(from.sin_port!=htons(39771)||from.sin_addr.s_addr!=htonl(INADDR_LOOPBACK)||n<26||std::memcmp(buf.data(),"AGT1",4)!=0)continue;
            uint64_t h=0,s=0;uint32_t a=0;
            std::memcpy(&h,buf.data()+4,8);std::memcpy(&s,buf.data()+12,8);std::memcpy(&a,buf.data()+20,4);
            if(h!=hash||s!=session||a>tick||tick-a>60||a<lastAnchor)continue;
            size_t pos=26;unsigned count=static_cast<unsigned char>(buf[25]);
            if(count>8||static_cast<unsigned char>(buf[24])>1)continue;
            std::vector<std::vector<CCPoint>> next;bool ok=true;
            for(unsigned j=0;j<count&&ok;++j){
                if(pos>=static_cast<size_t>(n)){ok=false;break;}
                unsigned points=static_cast<unsigned char>(buf[pos++]);
                if(points==0||points>40||pos+points*8>static_cast<size_t>(n)){ok=false;break;}
                std::vector<CCPoint> path;path.reserve(points);
                for(unsigned k=0;k<points;++k){
                    float x,y;std::memcpy(&x,buf.data()+pos,4);std::memcpy(&y,buf.data()+pos+4,4);pos+=8;
                    if(!std::isfinite(x)||!std::isfinite(y)||std::abs(x)>1e6f||std::abs(y)>1e6f){ok=false;break;}
                    path.emplace_back(x,y);
                }
                next.push_back(std::move(path));
            }
            if(ok&&pos==static_cast<size_t>(n)){paths=std::move(next);partial=buf[24]!=0;lastAnchor=a;lastPacket=Clock::now();}
        }
    }
};
Bridge bridge;
bool active(GJBaseGameLayer* l){
    auto* pl=PlayLayer::get();
    if(!pl||static_cast<GJBaseGameLayer*>(pl)!=l||!pl->m_isPracticeMode||!bridge.exported||!Mod::get()->getSettingValue<bool>("enabled"))return false;
    auto* p=l->m_player1;
    return p&&!p->m_isDead&&!p->m_isLocked&&!p->m_isUpsideDown&&!l->m_gameState.m_isDualMode&&
        !p->m_isShip&&!p->m_isBall&&!p->m_isBird&&!p->m_isDart&&!p->m_isRobot&&!p->m_isSpider&&!p->m_isSwing;
}
void render(GJBaseGameLayer* l){
    auto* p=l->m_player1;
    if(!p||!p->getParent())return;
    auto* parent=p->getParent();
    auto* node=static_cast<CCDrawNode*>(parent->getChildByTag(tag));
    if(node)node->clear();
    if(!active(l))return;
    bridge.receive();
    if(bridge.tick-bridge.lastAnchor>60||Clock::now()-bridge.lastPacket>std::chrono::milliseconds(300))return;
    if(!node){node=CCDrawNode::create();parent->addChild(node,1000,tag);}
    ccColor4F color=bridge.partial?ccColor4F{1.f,.65f,.2f,.5f}:ccColor4F{.25f,.9f,1.f,.65f};
    for(const auto& path:bridge.paths)for(size_t i=1;i<path.size();++i)node->drawSegment(path[i-1],path[i],.8f,color);
}
}
class $modify(AGDPlayLayer,PlayLayer){
    bool init(GJGameLevel* level,bool dontCreateObjects){
        if(!PlayLayer::init(level,dontCreateObjects))return false;
        bridge.exportLevel(level);return true;
    }
    void resetLevel(){bridge.reset();PlayLayer::resetLevel();}
    void onExit(){bridge.exported=false;bridge.reset();bridge.close();PlayLayer::onExit();}
};
class $modify(AGDGameLayer,GJBaseGameLayer){
    void processCommands(float dt,bool isHalfTick,bool isLastTick){
        if(active(this))bridge.send(m_player1);
        else if(bridge.previous)bridge.reset();
        GJBaseGameLayer::processCommands(dt,isHalfTick,isLastTick);
    }
    void update(float dt){
        GJBaseGameLayer::update(dt);
        if(static_cast<GJBaseGameLayer*>(PlayLayer::get())==this)render(this);
    }
};
