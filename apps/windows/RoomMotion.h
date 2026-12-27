#pragma once
#include "GlassMotion.h"

namespace winrt::Audnext::implementation {
hstring cueTime(int64_t ms,bool hours);
struct RoomMotion {
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
    motion::Spring origin,emphasis,progress;
    motion::Clock::time_point last{},lastInput{};
    bool resting{};
    AudGlassLines plan{};
    int focus{-1},boundOrigin{-1};
    bool preview{},active{},hasText{},arrange{};
    double width{},goal{};
    std::string token;
    int64_t shift{};
    struct Pull {
        AudGlassPull pose{};
        int anchor{-1},before{-1};
        uint32_t id{};
        float from{};
        bool active{},claiming{},wheel{};
    } pull;
    Microsoft::UI::Dispatching::DispatcherQueueTimer settle{nullptr};
    // Slider time is local. Retain an identity until the native thumb
    // releases capture or the current line changes underneath it.
    int64_t start{},end{},scrubAt{-1},beforeDrag{};
    bool moving{},held{},suppress{},keyed{};
    uint64_t gesture{};
    Microsoft::UI::Dispatching::DispatcherQueueTimer seek{nullptr};
};
}
