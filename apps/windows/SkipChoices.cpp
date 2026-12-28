#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <array>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key=Windows::System::VirtualKey;
namespace {
constexpr std::array seconds{0,5,10,15,30,60};
}

void MainWindow::setupSkipChoices() {
    const auto weak=get_weak();
    for (bool outro:{false,true}) {
        auto grid=outro ? OutroChoices():IntroChoices();
        auto side=hstring(outro ? L"片尾":L"片头");
        for (int i=0;i<static_cast<int>(seconds.size());++i) {
            grid.ColumnDefinitions().Append(ColumnDefinition{});
            Primitives::ToggleButton key;
            key.Style(desk::style(L"ShelfChoice"));
            key.HorizontalAlignment(HorizontalAlignment::Stretch);
            key.VerticalAlignment(VerticalAlignment::Stretch);
            key.MinWidth(0);
            key.MinHeight(28);
            key.Height(28);
            key.CornerRadius({14,14,14,14});
            key.Padding({2,0,2,0});
            key.FontSize(12);
            const auto label=seconds[i] ? winrt::to_hstring(seconds[i])+L" 秒":hstring(L"关");
            key.Content(box_value(label));
            desk::label(key,seconds[i] ? side+L"跳过 "+label:L"关闭"+side+L"跳过");
            Grid::SetColumn(key,i);
            grid.Children().Append(key);
            skipChoices_[outro].keys.push_back(key);
            key.Click([weak,outro,i](auto&&,auto&&) {
                if (auto self=weak.get()) self->chooseSkipSeconds(outro,i);
            });
            key.KeyDown([weak,outro,i](auto&&,auto&& event) {
                if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
                int index=i;
                switch (event.Key()) {
                case Key::Left: --index; break;
                case Key::Right: ++index; break;
                case Key::Home: index=0; break;
                case Key::End: index=static_cast<int>(seconds.size())-1; break;
                default: return;
                }
                event.Handled(true);
                if (index<0 || index>=static_cast<int>(seconds.size()) || index==i) return;
                if (auto self=weak.get(); self && self->ApplySkip().IsEnabled()) {
                    self->skipChoices_[outro].keys[index].Focus(FocusState::Keyboard);
                    self->chooseSkipSeconds(outro,index);
                }
            });
        }
    }
    RevertSkip().Click([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->resetSkipDraft();
    });
}

void MainWindow::chooseSkipSeconds(bool outro,int index) {
    if (!ApplySkip().IsEnabled() || index<0 || index>=static_cast<int>(seconds.size())) return;
    auto field=outro ? OutroSeconds():IntroSeconds();
    if (field.Value()!=seconds[index]) field.Value(seconds[index]);
    else showSkipChoices();
}

void MainWindow::showSkipChoices(bool refresh) {
    const auto start=IntroSeconds().Value(),end=OutroSeconds().Value();
    RevertSkip().IsEnabled(ApplySkip().IsEnabled() && (start!=draftRule_.intro || end!=draftRule_.outro));
    ClearSkip().IsEnabled(ApplySkip().IsEnabled() && (start!=0 || end!=0));
    for (bool outro:{false,true}) {
        auto& choice=skipChoices_[outro];
        auto ring=outro ? OutroRing():IntroRing();
        const auto previous=choice.selected;
        choice.selected=-1;
        for (size_t i=0;i<choice.keys.size();++i) {
            auto const& key=choice.keys[i];
            if (refresh) key.Style(desk::style(glassLayout()?L"SegmentTab":L"ShelfChoice"));
            bool selected=(outro ? end:start)==seconds[i];
            if (selected) choice.selected=static_cast<int>(i);
            key.IsChecked(selected);
            key.FontWeight({static_cast<uint16_t>(selected ? 600:400)});
        }
        if (refresh || previous!=choice.selected)
            movePreset(ring,static_cast<int>(seconds.size()),!refresh && SkipOptions().IsOpen() ? previous:-1,choice.selected,0);
    }
}

void MainWindow::resetSkipDraft() {
    if (!ApplySkip().IsEnabled()) return;
    IntroSeconds().Value(draftRule_.intro);
    OutroSeconds().Value(draftRule_.outro);
    guideSkip();
}

void MainWindow::lockSkip(bool saving) {
    ApplySkip().IsEnabled(!saving);
    for (auto const& group:{IntroEditor(),OutroEditor()}) {
        group.IsHitTestVisible(!saving);
        group.Opacity(saving ? 0.65:1.);
    }
    for (auto const& choice:skipChoices_)
        for (auto const& key:choice.keys) key.IsEnabled(!saving);
    for (auto const& field:{IntroSeconds(),OutroSeconds()}) field.IsEnabled(!saving);
    for (auto const& bar:{IntroSlider(),OutroSlider()}) bar.IsEnabled(!saving);
    for (auto const& button:{UseIntro(),UseOutro()}) button.IsEnabled(!saving);
    IntroLess().IsEnabled(!saving && IntroSeconds().Value()>0);
    IntroMore().IsEnabled(!saving && IntroSeconds().Value()<180);
    OutroLess().IsEnabled(!saving && OutroSeconds().Value()>0);
    OutroMore().IsEnabled(!saving && OutroSeconds().Value()<180);
    showSkipChoices();
}
}
