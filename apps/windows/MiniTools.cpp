#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <array>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key=Windows::System::VirtualKey;

namespace {
struct Tool {
    wchar_t const* title;
    wchar_t const* icon;
    uint32_t palette;
    Key shortcut;
};
constexpr std::array<Tool,6> tools{{
    {L"播放倍速",L"audio-lines",0,Key::Number0},
    {L"片头片尾",L"skip-forward",2,Key::S},
    {L"音效",L"equalizer",1,Key::E},
    {L"定时关闭",L"timer",4,Key::T},
    {L"应用音量",L"volume",5,Key::V},
    {L"全部设置",L"settings",6,Key::K}
}};
}

// A hidden button cannot anchor a flyout. Keep the folded window at its
// original size and attach the ordinary controls to its visible tool key.
Button MainWindow::toolAnchor(Button const& button) {
    return compact_ && singleLine_ ? MiniSettings():button;
}

void MainWindow::setupMiniTools() {
    const auto weak=get_weak();
    MiniSettings().Click([weak](auto&&,auto&&) {
        if (auto self=weak.get(); self && !self->busy_ && self->compact_) {
            if (self->singleLine_) self->showMiniTools();
            else self->openSettings("tools");
        }
    });
    MiniTools().Closed([weak](auto&&,auto&&) {
        auto self=weak.get();
        if (!self) return;
        const int index=self->miniToolIndex_;
        const auto token=self->miniToolsToken_;
        self->miniToolIndex_=-1;
        self->miniToolsToken_=0;
        self->MiniToolsGrid().Children().Clear();
        self->miniTools_.clear();
        self->MiniToolsTitle().Text(L"");
        if (index<0 || static_cast<size_t>(index)>=tools.size()) return;
        // Let the closed flyout restore its previous light and focus tree
        // before opening another, even if an OS animation is enabled.
        self->Root().DispatcherQueue().TryEnqueue([weak,index,token] {
            auto owner=weak.get();
            if (!owner || owner->busy_ || !owner->compact_ || !owner->singleLine_ ||
                !owner->activePlayer() || owner->transportRate_.token!=token || owner->MiniTools().IsOpen()) return;
            owner->shortcut(tools[index].shortcut);
            if (owner->offlineSmoke_ && tools[index].shortcut==Key::T) owner->snapshot(L"minitimer");
        });
    });
}

void MainWindow::showMiniTools() {
    if (MiniTools().IsOpen()) { dismissMiniTools(); return; }
    if (!compact_ || !singleLine_ || !activePlayer() || !transportRate_.token || miniToolsToken_) return;
    miniToolsToken_=transportRate_.token;
    miniToolIndex_=-1;
    const auto weak=get_weak();
    const auto grid=MiniToolsGrid();
    MiniToolsTitle().Text(winrt::to_hstring(playing_.title));
    for (int i=0;i<static_cast<int>(tools.size());++i) {
        auto const& action=tools[i];
        Button key;
        key.Style(desk::style(usesGlass() ? L"GlassMenu":L"PanelMenu"));
        key.HorizontalAlignment(HorizontalAlignment::Stretch);
        key.VerticalAlignment(VerticalAlignment::Stretch);
        key.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        key.Padding({10,0,8,0});
        key.CornerRadius({17,17,17,17});
        Automation::AutomationProperties::SetName(key,action.title);
        Grid row;
        row.ColumnSpacing(8);
        ColumnDefinition badge,copy,edge;
        badge.Width({36,GridUnitType::Pixel});
        edge.Width({12,GridUnitType::Pixel});
        row.ColumnDefinitions().Append(badge);
        row.ColumnDefinitions().Append(copy);
        row.ColumnDefinitions().Append(edge);
        Border plate;
        plate.Background(desk::color(0x23C8AB,33));
        plate.CornerRadius({10,10,10,10});
        plate.Height(36);
        plate.Child(desk::icon(action.icon,18));
        row.Children().Append(plate);
        StackPanel text;
        text.Spacing(2);
        text.VerticalAlignment(VerticalAlignment::Center);
        TextBlock heading;
        heading.Text(action.title);
        heading.FontWeight({600});
        heading.FontSize(14);
        text.Children().Append(heading);
        TextBlock detail;
        detail.Style(desk::style(L"Note"));
        detail.FontSize(12);
        detail.TextTrimming(TextTrimming::CharacterEllipsis);
        text.Children().Append(detail);
        Grid::SetColumn(text,1);
        row.Children().Append(text);
        auto arrow=desk::icon(L"chevron-right",12);
        arrow.Opacity(0.68);
        Grid::SetColumn(arrow,2);
        row.Children().Append(arrow);
        key.Content(row);
        styleCommand(key,plate,arrow,action.palette);
        Grid::SetColumn(key,i%2);
        Grid::SetRow(key,i/2);
        grid.Children().Append(key);
        miniTools_.push_back({key,detail});
        key.Click([weak,i](auto&&,auto&&) {
            if (auto self=weak.get()) self->chooseMiniTool(i);
        });
        key.KeyDown([weak,i](auto&&,auto&& event) {
            if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
            auto self=weak.get();
            if (!self) return;
            int next=i;
            switch (event.Key()) {
            case Key::Left: if (i%2) --next; break;
            case Key::Right: if (!(i%2)) ++next; break;
            case Key::Up: next-=2; break;
            case Key::Down: next+=2; break;
            case Key::Home: next=0; break;
            case Key::End: next=static_cast<int>(tools.size())-1; break;
            default: return;
            }
            event.Handled(true);
            if (next>=0 && static_cast<size_t>(next)<self->miniTools_.size())
                self->miniTools_[next].key.Focus(FocusState::Keyboard);
        });
    }
    updateMiniTools();
    MiniTools().ShowAt(MiniSettings());
}

void MainWindow::updateMiniTools() {
    if (!compact_ || !singleLine_ || !activePlayer() || miniToolsToken_!=transportRate_.token) {
        dismissMiniTools();
        return;
    }
    auto set=[this](size_t index,hstring const& value) {
        if (index>=miniTools_.size()) return;
        auto& tool=miniTools_[index];
        if (tool.detail.Text()==value) return;
        tool.detail.Text(value);
        Automation::AutomationProperties::SetHelpText(tool.key,value);
        ToolTipService::SetToolTip(tool.key,box_value(hstring(tools[index].title)+L" · "+value));
    };
    const auto& preset=toolIndicators_;
    wchar_t speed[24]{};
    swprintf_s(speed,L"%g×",transportRate_.percent/100.);
    set(0,hstring(speed)+(transportRate_.independent ? L" · 本书":L" · 默认"));
    set(1,!preset.intro && !preset.outro ? hstring(L"未设置"):
        L"头 "+winrt::to_hstring(preset.intro)+L" 秒 · 尾 "+winrt::to_hstring(preset.outro)+L" 秒");
    set(2,(preset.effect.empty() ? hstring(L"原声"):winrt::to_hstring(preset.effect))+(preset.fast ? L" · 快节奏":L""));
    const auto label=sleepLabel();
    set(3,label.empty() ? hstring(L"未设置"):label);
    set(4,volume_.disconnected ? hstring(L"设备已断开"):volume_.muted || !volume_.percent ?
        hstring(L"已静音"):winrt::to_hstring(volume_.percent)+L"%");
    set(5,L"我的收听");
}

void MainWindow::chooseMiniTool(int index) {
    if (busy_ || !MiniTools().IsOpen() || index<0 || static_cast<size_t>(index)>=miniTools_.size()) return;
    miniToolIndex_=index;
    MiniTools().Hide();
}

void MainWindow::dismissMiniTools() {
    miniToolIndex_=-1;
    if (MiniTools().IsOpen()) MiniTools().Hide();
}
}
