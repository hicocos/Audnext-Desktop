#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key=Windows::System::VirtualKey;
using namespace std::chrono_literals;

void MainWindow::chooseCategory(std::string const& id) {
    auto locate=[this](std::string const& key) {
        return std::find_if(toolGroups_.begin(),toolGroups_.end(),[&](auto const& entry){ return entry.id==key; });
    };
    auto next=locate(id);
    if (next==toolGroups_.end() || next->tab.Visibility()!=Visibility::Visible) return;
    auto old=locate(selectedGroup_);
    const bool changed=old!=next || CategoryLens().Visibility()!=Visibility::Visible;
    const int direction=old<=next ? 1:-1;
    selectedGroup_=id;
    filterTools(true,true);
    next->tab.StartBringIntoView();
    if (changed) revealCategory(direction);
}

// Only local navigation keys are consumed. Text composition, activation
// and the rest of the tab chain remain in the native control.
bool MainWindow::moveCategory(Button const& source,Key key) {
    std::vector<Button> tabs,rows;
    Button current{nullptr},first{nullptr};
    std::string id;
    for (auto const& group:toolGroups_) {
        if (group.tab.Visibility()!=Visibility::Visible) continue;
        tabs.push_back(group.tab);
        if (source==group.tab) { id=group.id; first=group.first; }
        if (group.card.Visibility()!=Visibility::Visible) continue;
        for (auto const& item:group.commands) {
            auto const& button=item.button;
            if (button.Visibility()!=Visibility::Visible) continue;
            rows.push_back(button);
            if (source==button) current=group.tab;
        }
    }
    auto focus=[](Button const& target) {
        if (target) {
            target.StartBringIntoView();
            target.Focus(FocusState::Keyboard);
        }
    };
    if (!id.empty() && key==Key::Right) {
        chooseCategory(id);
        focus(first);
        return true;
    }
    if (current && key==Key::Left) { focus(current); return true; }
    const auto& items=current ? rows:tabs;
    auto it=std::find(items.begin(),items.end(),source);
    if (it==items.end()) return false;
    switch (key) {
    case Key::Up:
        if (it!=items.begin()) --it;
        else if (current) { ToolFilter().Focus(FocusState::Keyboard); return true; }
        break;
    case Key::Down: if (it+1!=items.end()) ++it; break;
    case Key::Home: it=items.begin(); break;
    case Key::End: it=items.end()-1; break;
    default: return false;
    }
    if (source==*it) return true;
    focus(*it);
    if (!current) {
        for (auto const& group:toolGroups_)
            if (group.tab==*it) { chooseCategory(group.id); break; }
    }
    return true;
}

void MainWindow::revealCategory(int direction) {
    using namespace Media::Animation;
    if (!glassMoves()) return;
    Storyboard story;
    int index=0;
    for (auto const& group:toolGroups_) {
        if (group.card.Visibility()!=Visibility::Visible) continue;
        for (auto const& item:group.commands) {
            auto const& button=item.button;
            if (button.Visibility()!=Visibility::Visible || index>=8) continue;
            // The same button receives glass press/hover transforms. Use
            // Translation here so it can still scale while it arrives.
            auto lag=std::chrono::milliseconds(std::min(94,23*index));
            button.TranslationTransition(nullptr);
            button.Translation({0,direction*(10.f+index*1.5f),0});
            Vector3Transition settle;
            settle.Duration(lag+260ms);
            button.TranslationTransition(settle);
            button.Translation({0,0,0});
            DoubleAnimation fade;
            CubicEase easing;
            easing.EasingMode(EasingMode::EaseOut);
            fade.EasingFunction(easing);
            fade.FillBehavior(FillBehavior::Stop);
            fade.Duration(DurationHelper::FromTimeSpan(lag+190ms));
            fade.From(0.33);
            fade.To(1.);
            Storyboard::SetTarget(fade,button);
            Storyboard::SetTargetProperty(fade,L"Opacity");
            story.Children().Append(fade);
            ++index;
        }
    }
    if (index) story.Begin();
}
}
