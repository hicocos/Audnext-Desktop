#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.Peers.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key=Windows::System::VirtualKey;

namespace {
// Preserve the full command path for anything with a prompt or a
// confirmation (in particular, clearing a saved bedtime position).
bool directSetting(auto const& entry) {
    const auto& actions=entry.actions;
    if (actions.empty() || (entry.flags!=71 && entry.flags!=72)) return false;
    for (auto const& cmd:actions)
        if (cmd.action!=actions.front().action || !cmd.confirm.empty() || !cmd.prompt.empty()) return false;
    if (entry.flags==71) return actions.size()==1 && entry.at>=0 && entry.at<=1 && actions.front().arg==1-entry.at;
    return actions.size()>=2 && actions.size()<=6 &&
        std::count_if(actions.begin(),actions.end(),[](auto const& cmd){return cmd.tone=="selected";})==1;
}
}

MainWindow::PreferenceRow* MainWindow::preferenceFor(std::string const& action) {
    for (auto& row:settings_) if (row.entry.actions.front().action==action) return &row;
    return nullptr;
}

bool MainWindow::appendPreference(StackPanel const& content, PanelEntry const& entry) {
    if (!directSetting(entry)) return false;
    const auto ordinal=settings_.size();
    auto& state=settings_.emplace_back();
    state.entry=entry;
    Grid head;
    ColumnDefinition main,side;
    side.Width({1,GridUnitType::Auto});
    head.ColumnDefinitions().Append(main);
    head.ColumnDefinitions().Append(side);
    head.ColumnSpacing(16);
    StackPanel copy;
    copy.Spacing(5);
    TextBlock title;
    title.Text(winrt::to_hstring(entry.title));
    title.FontWeight({600});
    title.FontSize(readingSize(16));
    title.TextWrapping(TextWrapping::Wrap);
    copy.Children().Append(title);
    state.detail=TextBlock();
    state.detail.Style(desk::style(L"Note"));
    state.detail.FontSize(readingSize(13));
    state.detail.TextWrapping(TextWrapping::Wrap);
    copy.Children().Append(state.detail);
    head.Children().Append(copy);
    content.Children().Append(head);
    const auto weak=get_weak();
    if (entry.flags==71) {
        Grid well;
        Grid::SetColumn(well,1);
        well.VerticalAlignment(VerticalAlignment::Center);
        ToggleSwitch input;
        state.toggle=input;
        input.MinWidth(0);
        input.OnContent(box_value(hstring{}));
        input.OffContent(box_value(hstring{}));
        input.IsOn(entry.at!=0);
        desk::label(input,title.Text());
        Automation::AutomationProperties::SetHelpText(input,winrt::to_hstring(entry.info));
        Border face;
        face.VerticalAlignment(VerticalAlignment::Center);
        face.HorizontalAlignment(HorizontalAlignment::Center);
        face.IsHitTestVisible(false);
        face.Visibility(Visibility::Collapsed);
        Automation::AutomationProperties::SetAccessibilityView(face,Automation::Peers::AccessibilityView::Raw);
        well.Children().Append(input);
        well.Children().Append(face);
        head.Children().Append(well);
        bindSwitch(input,face);
        copy.Background(desk::color(0,0));
        copy.Tapped([weak,ordinal,source=winrt::make_weak(input)](auto&&,auto&& event) {
            auto self=weak.get();
            auto key=source.get();
            if (self && !self->busy_ && key && key.IsEnabled() && ordinal<self->settings_.size() &&
                self->settings_[ordinal].toggle==key) {
                key.IsOn(!key.IsOn());
                event.Handled(true);
            }
        });
        input.Toggled([weak,ordinal](auto&& sender,auto&&) {
            auto self=weak.get();
            if (!self || ordinal>=self->settings_.size()) return;
            auto& row=self->settings_[ordinal];
            if (!row.changing && row.toggle==sender && row.toggle.IsOn()!=(row.entry.at==1))
                self->changePreference(ordinal,0);
        });
    } else {
        Grid tray;
        tray.CornerRadius({20,20,20,20});
        tray.Padding({3,3,3,3});
        tray.BorderThickness({1,1,1,1});
        const bool night=LibraryPlate().ActualTheme()==ElementTheme::Dark;
        tray.Background(desk::color(night ? 0x031524:0x274E68,night ? 84:18));
        tray.BorderBrush(desk::color(0xFFFFFF,night ? 35:184));
        state.ring=Border();
        state.ring.IsHitTestVisible(false);
        Automation::AutomationProperties::SetAccessibilityView(state.ring,Automation::Peers::AccessibilityView::Raw);
        tray.Children().Append(state.ring);
        for (size_t i=0;i<entry.actions.size();++i) {
            auto const& cmd=entry.actions[i];
            tray.ColumnDefinitions().Append(ColumnDefinition{});
            Primitives::ToggleButton button;
            button.Style(desk::style(glassLayout()?L"SegmentTab":L"ShelfChoice"));
            button.HorizontalAlignment(HorizontalAlignment::Stretch);
            button.VerticalAlignment(VerticalAlignment::Stretch);
            button.MinWidth(0);
            button.MinHeight(34);
            button.Padding({4,0,4,0});
            auto label=winrt::to_hstring(cmd.label);
            if (label.size()>1 && label[0]==L'✓' && label[1]==L' ') label=hstring(std::wstring_view(label).substr(2));
            button.Content(box_value(label));
            desk::label(button,title.Text()+L"，"+label);
            button.Click([weak,ordinal,i](auto&& sender,auto&&) {
                if (auto self=weak.get(); self && ordinal<self->settings_.size()) {
                    auto& row=self->settings_[ordinal];
                    if (i<row.keys.size() && row.keys[i]==sender) self->changePreference(ordinal,i);
                }
            });
            button.KeyDown([weak,ordinal,i](auto&&,auto&& event) {
                if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
                auto self=weak.get();
                if (!self || ordinal>=self->settings_.size()) return;
                auto const& keys=self->settings_[ordinal].keys;
                if (i>=keys.size()) return;
                auto next=i;
                switch (event.Key()) {
                case Key::Left: if (i>0) --next; break;
                case Key::Right: if (i+1<keys.size()) ++next; break;
                case Key::Home: next=0; break;
                case Key::End: next=keys.size()-1; break;
                default: return;
                }
                event.Handled(true);
                if (next==i || self->busy_) return;
                keys[next].Focus(FocusState::Keyboard);
                self->changePreference(ordinal,next);
            });
            Grid::SetColumn(button,static_cast<int>(i));
            tray.Children().Append(button);
            state.keys.push_back(button);
        }
        content.Children().Append(tray);
    }
    showPreference(state);
    return true;
}

void MainWindow::showPreference(PreferenceRow& state) {
    state.changing=true;
    auto const& entry=state.entry;
    state.detail.Visibility(entry.info.empty() ? Visibility::Collapsed:Visibility::Visible);
    if (state.detail.Text()!=winrt::to_hstring(entry.info)) state.detail.Text(winrt::to_hstring(entry.info));
    if (state.toggle) {
        state.toggle.IsOn(entry.at!=0);
    } else {
        const int previous=state.selected;
        for (size_t i=0;i<state.keys.size();++i) {
            const bool active=entry.actions[i].tone=="selected";
            auto key=state.keys[i];
            key.IsChecked(active);
            key.FontWeight({static_cast<uint16_t>(active ? 600:400)});
            if (active) state.selected=static_cast<int>(i);
        }
        if (previous!=state.selected) {
            movePreset(state.ring,static_cast<int>(state.keys.size()),previous,state.selected,0);
            if (glassLayout()) paintPreset(state.ring);
        }
    }
    state.changing=false;
}

void MainWindow::changePreference(size_t ordinal,size_t index) {
    if (ordinal>=settings_.size()) return;
    auto& row=settings_[ordinal];
    if (row.changing || index>=row.entry.actions.size()) return;
    if (busy_ || row.selected==static_cast<int>(index) ||
        LibraryOverlay().Visibility()!=Visibility::Visible) {
        showPreference(row);
        return;
    }
    auto const& cmd=row.entry.actions[index];
    requestPanel(cmd.action,cmd.key,cmd.value,cmd.arg);
}

// A local setting reply can update the existing controls. Keep the
// reader's scroll offset and the focused native key intact. A new row,
// permission change or a new bedtime shortcut takes the full render path.
bool MainWindow::refreshPreferences(PanelData const& data,std::string const& action) {
    // A theme change also replaces the account save command.
    const bool layout=action=="mini.line" && miniLayouts_.size()==2;
    if (action=="appearance.theme" || (!layout && !preferenceFor(action)) || settingRows_!=data.rows.size() ||
        LibraryTitle().Text()!=winrt::to_hstring(data.title)) return false;
    size_t n=0;
    for (auto const& row:data.rows) {
        for (auto const& cmd:row.actions) if (cmd.action=="bedtime.play") return false;
        if (!directSetting(row)) continue;
        if (n>=settings_.size()) return false;
        auto const& old=settings_[n++].entry;
        if (old.flags!=row.flags || old.title!=row.title || old.actions.size()!=row.actions.size()) return false;
        for (size_t i=0;i<row.actions.size();++i) {
            if (old.actions[i].action!=row.actions[i].action ||
                (row.flags==72 && old.actions[i].arg!=row.actions[i].arg)) return false;
        }
    }
    if (n!=settings_.size()) return false;
    if (action.starts_with("mini.")) refreshMiniLayouts();
    LibraryNote().Text(winrt::to_hstring(data.note));
    n=0;
    for (auto const& row:data.rows) {
        if (!directSetting(row)) continue;
        auto& state=settings_[n++];
        state.entry=row;
        showPreference(state);
    }
    return true;
}
}
