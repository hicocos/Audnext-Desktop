#pragma once
#include <algorithm>
#include <chrono>
#include <cmath>

namespace winrt::Audnext::implementation::motion {
using Clock = std::chrono::steady_clock;

// Integrate elapsed time in small steps. A busy UI thread can skip timer
// deliveries. Clamp long pauses so returning from sleep never overshoots.
inline double elapsed(Clock::time_point& previous) {
    auto now=Clock::now();
    const auto dt=previous==Clock::time_point{} ? 0.0 : std::chrono::duration<double>(now-previous).count();
    previous=now;
    return std::clamp(dt,0.0,0.12);
}

struct Spring {
    double value{},speed{};

    bool step(double goal,double dt,bool animate=true,double stiffness=492,double damping=30) {
        if (animate) {
            while (dt>0) {
                const auto h=std::min(1.0/120,dt);
                speed+=((goal-value)*stiffness-speed*damping)*h;
                value+=speed*h;
                dt-=h;
            }
            if (std::abs(value-goal)+std::abs(speed)*0.025>0.001) return true;
        }
        value=goal;
        speed=0;
        return false;
    }
};
}
