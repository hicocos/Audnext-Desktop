#pragma once
#include <chrono>
#include <audnext.h>

namespace winrt::Audnext::implementation::motion {
using Clock = std::chrono::steady_clock;

inline double elapsed(Clock::time_point& previous) {
    auto now=Clock::now();
    const auto dt=previous==Clock::time_point{} ? 0.0 : std::chrono::duration<double>(now-previous).count();
    previous=now;
    return dt;
}

struct Spring {
    double value{},speed{};

    bool step(double goal,double dt,bool animate=true,uint32_t curve=AUD_SPRING_CONTROL) {
        auto state=aud_glass_step({value,speed},goal,animate ? dt:-1,curve);
        value=state.value;
        speed=state.velocity;
        return value!=goal || speed!=0;
    }
};
}
