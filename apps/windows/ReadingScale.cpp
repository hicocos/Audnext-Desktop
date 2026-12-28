#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.Peers.h>
#include <array>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key=Windows::System::VirtualKey;
namespace {
constexpr std::array sizes{80,100,120,150};
}

// The same native slider and digit layers survive a change in reading
// size. Their parent card is detached before the panel is rebuilt.
void MainWindow::setupReadingScale() {
    auto& s=readingScale_;
    const auto weak=get_weak();
    s.root=StackPanel();
    s.root.Spacing(8);
    Grid heading;
    s.title=TextBlock();
    s.title.VerticalAlignment(VerticalAlignment::Center);
    s.title.FontWeight({600});
    heading.Children().Append(s.title);
    s.value=TextBlock();
    s.value.FontSize(21);
    s.value.FontWeight({600});
    s.value.HorizontalAlignment(HorizontalAlignment::Right);
    s.value.VerticalAlignment(VerticalAlignment::Center);
    Automation::AutomationProperties::SetName(s.value,L"阅读字号");
    heading.Children().Append(s.value);
    s.digits=Canvas();
    s.digits.Height(32);
    s.digits.HorizontalAlignment(HorizontalAlignment::Right);
    s.digits.IsHitTestVisible(false);
    Automation::AutomationProperties::SetAccessibilityView(s.digits,Automation::Peers::AccessibilityView::Raw);
    heading.Children().Append(s.digits);
    s.root.Children().Append(heading);
    Border example;
    example.CornerRadius({13,13,13,13});
    example.Padding({12,5,12,5});
    example.MinHeight(51);
    example.Background(desk::color(0x159982,18));
    s.sample=TextBlock();
    s.sample.TextWrapping(TextWrapping::Wrap);
    s.sample.TextAlignment(TextAlignment::Center);
    s.sample.VerticalAlignment(VerticalAlignment::Center);
    example.Child(s.sample);
    s.root.Children().Append(example);
    Grid track;
    track.ColumnSpacing(10);
    for (int i=0;i<3;++i) {
        ColumnDefinition col;
        if (i!=1) col.Width({36,GridUnitType::Pixel});
        track.ColumnDefinitions().Append(col);
    }
    auto step=[&](int change) {
        Button key;
        key.Content(box_value(hstring(change<0 ? L"−":L"+")));
        key.Padding({});
        key.MinWidth(0);
        key.HorizontalAlignment(HorizontalAlignment::Stretch);
        key.Height(32);
        key.FontSize(18);
        key.CornerRadius({16,16,16,16});
        desk::tip(key,change<0 ? L"减小 5%":L"增大 5%");
        Grid::SetColumn(key,change<0 ? 0:2);
        track.Children().Append(key);
        key.Click([weak,change](auto&&,auto&&) {
            if (auto self=weak.get();self && !self->busy_ && self->readingScale_.host) {
                self->previewReadingScale(self->readingScale_.draft+change);
                self->commitReadingScale();
            }
        });
        return key;
    };
    s.less=step(-5);
    s.slider=Slider();
    s.slider.Minimum(80);
    s.slider.Maximum(150);
    s.slider.SmallChange(5);
    s.slider.LargeChange(10);
    s.slider.StepFrequency(5);
    s.slider.IsThumbToolTipEnabled(false);
    s.slider.MinHeight(0);
    s.slider.Height(32);
    s.slider.Value(100);
    Automation::AutomationProperties::SetName(s.slider,L"阅读字号百分比");
    Automation::AutomationProperties::SetHelpText(s.slider,L"左右键调整，拖动预览，松开后应用到本机");
    Grid::SetColumn(s.slider,1);
    track.Children().Append(s.slider);
    s.track=Border();
    s.track.Height(24);
    s.track.VerticalAlignment(VerticalAlignment::Center);
    s.track.IsHitTestVisible(false);
    Automation::AutomationProperties::SetAccessibilityView(s.track,Automation::Peers::AccessibilityView::Raw);
    Grid::SetColumn(s.track,1);
    track.Children().Append(s.track);
    s.more=step(5);
    s.root.Children().Append(track);

    Grid picks;
    picks.Padding({3,3,3,3});
    picks.CornerRadius({19,19,19,19});
    picks.BorderThickness({1,1,1,1});
    picks.BorderBrush(desk::color(0xFFFFFF,138));
    picks.Background(desk::color(0x274E68,18));
    s.ring=Border();
    s.ring.IsHitTestVisible(false);
    Automation::AutomationProperties::SetAccessibilityView(s.ring,Automation::Peers::AccessibilityView::Raw);
    picks.Children().Append(s.ring);
    for (int i=0;i<static_cast<int>(sizes.size());++i) {
        picks.ColumnDefinitions().Append(ColumnDefinition{});
        Primitives::ToggleButton key;
        key.MinWidth(0);
        key.MinHeight(32);
        key.Padding({4,0,4,0});
        key.HorizontalAlignment(HorizontalAlignment::Stretch);
        auto label=winrt::to_hstring(sizes[i])+L"%";
        key.Content(box_value(label));
        desk::label(key,L"阅读字号，"+label);
        Grid::SetColumn(key,i);
        picks.Children().Append(key);
        s.keys.push_back(key);
        key.Click([weak,i](auto&&,auto&&) {
            if (auto self=weak.get();self && self->readingScale_.host) {
                self->previewReadingScale(self->busy_ ? self->readingScale_.original:sizes[i]);
                if (!self->busy_) self->commitReadingScale();
            }
        });
        key.KeyDown([weak,i](auto&&,auto&& event) {
            if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
            int next=i;
            switch (event.Key()) {
            case Key::Left: --next; break;
            case Key::Right: ++next; break;
            case Key::Home: next=0; break;
            case Key::End: next=static_cast<int>(sizes.size())-1; break;
            default: return;
            }
            event.Handled(true);
            if (next==i || next<0 || next>=static_cast<int>(sizes.size())) return;
            if (auto self=weak.get();self && !self->busy_ && self->readingScale_.host) {
                self->readingScale_.keys[next].Focus(FocusState::Keyboard);
                self->previewReadingScale(sizes[next]);
                self->commitReadingScale();
            }
        });
    }
    s.root.Children().Append(picks);
    s.hint=TextBlock();
    s.hint.Style(desk::style(L"Note"));
    s.hint.TextWrapping(TextWrapping::Wrap);
    s.root.Children().Append(s.hint);

    // A track click can change the value before PointerPressed bubbles
    // up. Defer keyboard/automation commits by one turn, never a drag.
    s.slider.ValueChanged([weak](auto&&,auto&& e) {
        auto self=weak.get();
        if (!self) return;
        auto& scale=self->readingScale_;
        if (scale.changing || !scale.host) return;
        self->previewReadingScale(static_cast<int>(std::round(e.NewValue()/5.))*5);
        if (scale.held) return;
        self->Root().DispatcherQueue().TryEnqueue([weak,revision=++scale.revision] {
            if (auto owner=weak.get();owner && owner->readingScale_.revision==revision && !owner->readingScale_.held)
                owner->commitReadingScale();
        });
    });
    for (auto e:{UIElement::PointerPressedEvent(),UIElement::PointerReleasedEvent(),
                 UIElement::PointerCanceledEvent(),UIElement::PointerCaptureLostEvent()}) {
        s.slider.AddHandler(e,box_value(Input::PointerEventHandler([weak,e](auto&&,auto&&) {
            auto self=weak.get();
            if (!self) return;
            auto& scale=self->readingScale_;
            if (!scale.host) return;
            if (e==UIElement::PointerPressedEvent()) { scale.held=true; return; }
            if (!scale.held) return;
            scale.held=false;
            ++scale.revision;
            if (e==UIElement::PointerCanceledEvent()) self->previewReadingScale(scale.original,false);
            else self->commitReadingScale();
        })),true);
    }
}

void MainWindow::detachReadingScale() {
    auto& s=readingScale_;
    ++s.revision;
    s.held=false;
    if (!s.host) return;
    auto parent=s.host;
    s.host=nullptr;
    parent.Child(nullptr);
}

bool MainWindow::appendReadingScale(StackPanel const& card,PanelEntry const& row) {
    if (row.flags!=73 || row.at<80 || row.at>150 || row.actions.empty() || readingScale_.host) return false;
    for (auto const& cmd:row.actions)
        if (cmd.action!="appearance.font" || !cmd.confirm.empty() || !cmd.prompt.empty()) return false;
    auto& s=readingScale_;
    s.host=Border();
    s.host.Child(s.root);
    card.Children().Append(s.host);
    s.title.Text(winrt::to_hstring(row.title));
    s.title.FontSize(readingSize(16));
    s.hint.Text(winrt::to_hstring(row.info));
    s.hint.FontSize(readingSize(13));
    s.sample.Text(winrt::to_hstring(row.detail));
    s.savedNote=LibraryNote().Text();
    s.original=static_cast<int>(row.at);
    previewReadingScale(s.original,false);
    return true;
}

void MainWindow::previewReadingScale(int value,bool animate) {
    auto& s=readingScale_;
    if (!s.host) return;
    s.changing=true;
    s.draft=std::clamp(value,80,150);
    if (!animate) {
        for (auto const& key:{s.less,s.more}) key.Style(desk::style(usesGlass()?L"GlassChoice":L"SoftAction"));
        for (auto const& key:s.keys) key.Style(desk::style(glassLayout()?L"SegmentTab":L"ShelfChoice"));
        s.value.Foreground(desk::color(LibraryPlate().ActualTheme()==ElementTheme::Dark ? 0x86E6CC:0x067669));
    }
    const auto hint=s.draft==s.original ? s.savedNote:hstring(L"正在预览阅读字号，松开滑杆后应用到本机");
    if (LibraryNote().Text()!=hint) LibraryNote().Text(hint);
    s.sample.FontSize(s.draft*0.15);
    if (!s.held && s.slider.Value()!=s.draft) s.slider.Value(s.draft);
    displayCounter(2,static_cast<uint32_t>(s.draft),animate);
    s.less.IsEnabled(s.draft>80);
    s.more.IsEnabled(s.draft<150);
    int previous=s.selected;
    s.selected=-1;
    for (size_t i=0;i<s.keys.size();++i) {
        bool selected=s.draft==sizes[i];
        if (selected) s.selected=static_cast<int>(i);
        s.keys[i].IsChecked(selected);
        s.keys[i].FontWeight({static_cast<uint16_t>(selected ? 600:400)});
    }
    if (!animate || previous!=s.selected) {
        movePreset(s.ring,static_cast<int>(sizes.size()),animate ? previous:-1,s.selected,0);
        if (animate && s.selected>=0) paintPreset(s.ring);
    }
    s.changing=false;
}

void MainWindow::commitReadingScale() {
    auto& s=readingScale_;
    if (!s.host || s.held || s.draft==s.original) return;
    if (busy_ || LibraryOverlay().Visibility()!=Visibility::Visible) {
        previewReadingScale(s.original,false);
        return;
    }
    requestPanel("appearance.font",{},{},s.draft);
}
}
