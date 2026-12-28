#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.Peers.h>
#include <cstring>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Key=Windows::System::VirtualKey;

// Scope the comparison to this visit. Remember only acknowledged presets,
// so a rejected write cannot turn into a new "switch back" destination.
void MainWindow::Comparison::present(Button const& button, std::vector<PanelCommand> const& presets,
                                    std::string const& original, int current, bool confirmed) {
    if (current<0 || static_cast<size_t>(current)>=presets.size()) return;
    const bool plain=presets[current].key==original;
    if (!plain && confirmed) partner=current;
    destination=-1;
    auto label=hstring(L"恢复原声");
    if (plain) {
        if (partner>=0 && static_cast<size_t>(partner)<presets.size() && presets[partner].key!=original) {
            destination=partner;
            label=L"切回"+winrt::to_hstring(presets[partner].label);
        }
    } else {
        for (size_t i=0;i<presets.size();++i)
            if (presets[i].key==original) { destination=static_cast<int>(i); break; }
    }
    button.Content(box_value(label));
    button.IsEnabled(destination>=0);
    desk::tip(button,label+L"，保留快节奏设置");
}

Image MainWindow::presetMark() {
    Image mark;
    mark.Width(27);
    mark.Height(17);
    mark.VerticalAlignment(VerticalAlignment::Center);
    mark.IsHitTestVisible(false);
    Automation::AutomationProperties::SetAccessibilityView(mark,Automation::Peers::AccessibilityView::Raw);
    return mark;
}

// Flyouts can be reused in a dark player over a light window. Use the
// palette of the current surface and hide the decoration in solid mode.
void MainWindow::refreshSoundMarks() {
    auto update=[this](auto const& marks,bool dark) {
        for (uint32_t i=0;i<marks.size();++i) {
            auto const& mark=marks[i];
            mark.Visibility(usesGlass() ? Visibility::Visible:Visibility::Collapsed);
            if (!usesGlass() || (mark.Source() && unbox_value_or<bool>(mark.Tag(),!dark)==dark)) continue;
            std::unique_ptr<AudImage,decltype(&aud_image_free)> data(aud_glass_sound_mark(i,dark),aud_image_free);
            if (!data) continue;
            Media::Imaging::WriteableBitmap image(96,60);
            auto bytes=image.PixelBuffer();
            if (bytes.Length()!=aud_image_size(data.get())) continue;
            std::memcpy(bytes.data(),aud_image_bytes(data.get()),bytes.Length());
            image.Invalidate();
            mark.Source(image);
            mark.Tag(box_value(dark));
        }
    };
    update(sound_.marks,SoundContent().ActualTheme()==ElementTheme::Dark);
    update(settingsSound_.marks,LibraryPlate().ActualTheme()==ElementTheme::Dark);
}

void MainWindow::buildSoundPanel(PanelData const& panel) {
    auto& state=settingsSound_;
    const auto weak=get_weak();
    state.columns=Root().ActualWidth()<690 ? 2:3;
    Grid toolbar;
    StackPanel line;
    line.Orientation(Orientation::Horizontal);
    line.Spacing(10);
    TextBlock label;
    label.Text(L"快节奏");
    label.FontWeight({600});
    label.VerticalAlignment(VerticalAlignment::Center);
    line.Children().Append(label);
    Grid holder;
    state.fast=ToggleSwitch();
    state.fast.MinWidth(0);
    state.fast.OnContent(box_value(hstring{}));
    state.fast.OffContent(box_value(hstring{}));
    desk::label(state.fast,L"快节奏，缩短较长的静音");
    Border face;
    face.HorizontalAlignment(HorizontalAlignment::Center);
    face.VerticalAlignment(VerticalAlignment::Center);
    face.IsHitTestVisible(false);
    face.Visibility(Visibility::Collapsed);
    Automation::AutomationProperties::SetAccessibilityView(face,Automation::Peers::AccessibilityView::Raw);
    holder.Children().Append(state.fast);
    holder.Children().Append(face);
    bindSwitch(state.fast,face);
    line.Children().Append(holder);
    TextBlock tip;
    tip.Style(desk::style(L"Note"));
    tip.Text(L"缩短较长的静音，可与音效一起使用");
    tip.VerticalAlignment(VerticalAlignment::Center);
    if (Root().ActualWidth()>585) line.Children().Append(tip);
    toolbar.Children().Append(line);
    state.compare=Button();
    state.compare.Style(desk::style(usesGlass() ? L"GlassChoice":L"SoftAction"));
    state.compare.HorizontalAlignment(HorizontalAlignment::Right);
    state.compare.VerticalAlignment(VerticalAlignment::Center);
    state.compare.Click([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->chooseSettingSound(self->settingsSound_.comparison.destination);
    });
    state.fast.Toggled([weak](auto&& sender,auto&&) {
        if (auto self=weak.get()) {
            auto& current=self->settingsSound_;
            if (current.changing || current.fast!=sender || current.toggle.action.empty()) return;
            if (self->busy_) { self->restoreSoundPanel(); return; }
            const auto& cmd=current.toggle;
            self->requestPanel(cmd.action,cmd.key,cmd.value,cmd.arg);
        }
    });
    toolbar.Children().Append(state.compare);
    LibraryRows().Children().Append(toolbar);

    Grid grid;
    grid.ColumnSpacing(8);
    grid.RowSpacing(8);
    for (int i=0;i<state.columns;++i) grid.ColumnDefinitions().Append(ColumnDefinition{});
    state.ring=Border();
    state.ring.IsHitTestVisible(false);
    Automation::AutomationProperties::SetAccessibilityView(state.ring,Automation::Peers::AccessibilityView::Raw);
    grid.Children().Append(state.ring);
    for (auto const& row:panel.rows) {
        if (row.actions.empty()) continue;
        const auto& cmd=row.actions.front();
        const auto index=static_cast<int>(state.commands.size());
        state.commands.push_back(cmd);
        if (index%state.columns==0) {
            RowDefinition def;
            def.Height({64,GridUnitType::Pixel});
            grid.RowDefinitions().Append(def);
        }
        Primitives::ToggleButton key;
        key.Style(desk::style(usesGlass() ? L"GlassPreset":L"ShelfChoice"));
        key.HorizontalAlignment(HorizontalAlignment::Stretch);
        key.VerticalAlignment(VerticalAlignment::Stretch);
        key.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        key.Padding({0,0,0,0});
        key.CornerRadius({16,16,16,16});
        StackPanel copy;
        copy.Spacing(3);
        copy.VerticalAlignment(VerticalAlignment::Center);
        Grid head;
        TextBlock name,detail;
        name.Text(winrt::to_hstring(row.title));
        name.FontWeight({600});
        name.VerticalAlignment(VerticalAlignment::Center);
        head.Children().Append(name);
        auto mark=presetMark();
        mark.HorizontalAlignment(HorizontalAlignment::Right);
        state.marks.push_back(mark);
        head.Children().Append(mark);
        detail.Style(desk::style(L"Note"));
        detail.FontSize(12);
        detail.Text(winrt::to_hstring(row.info));
        detail.TextTrimming(TextTrimming::CharacterEllipsis);
        copy.Children().Append(head);
        copy.Children().Append(detail);
        key.Content(copy);
        auto fit=[label=winrt::make_weak(copy)](auto&&,auto&& args) {
            if (auto content=label.get()) content.Width(std::max(55.,args.NewSize().Width-28.));
        };
        key.SizeChanged(fit);
        desk::label(key,name.Text()+L"  ·  "+detail.Text());
        key.Click([weak,index](auto&&,auto&&) {
            if (auto self=weak.get()) self->chooseSettingSound(index);
        });
        key.KeyDown([weak,index](auto&&,auto&& event) {
            if (::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_SHIFT)<0) return;
            auto self=weak.get();
            if (!self || self->busy_) return;
            auto& panel=self->settingsSound_;
            int col=panel.columns;
            int next=index;
            switch (event.Key()) {
            case Key::Left: if (index%col) --next; break;
            case Key::Right: if ((index+1)%col) ++next; break;
            case Key::Up: next-=col; break;
            case Key::Down: next+=col; break;
            case Key::Home: next=0; break;
            case Key::End: next=static_cast<int>(panel.buttons.size())-1; break;
            default: return;
            }
            event.Handled(true);
            if (next<0 || next==index || static_cast<size_t>(next)>=panel.buttons.size()) return;
            panel.buttons[next].Focus(FocusState::Keyboard);
            self->chooseSettingSound(next);
        });
        Grid::SetColumn(key,index%state.columns);
        Grid::SetRow(key,index/state.columns);
        grid.Children().Append(key);
        state.names.push_back(name);
        state.buttons.push_back(key);
    }
    LibraryRows().Children().Append(grid);
    refreshSoundMarks();
    updateSoundPanel(panel);
}

void MainWindow::restoreSoundPanel() {
    auto& state=settingsSound_;
    if (!state.fast || state.selected<0) return;
    state.changing=true;
    state.fast.IsOn(state.toggle.arg==0);
    for (size_t i=0;i<state.buttons.size();++i)
        state.buttons[i].IsChecked(static_cast<int>(i)==state.selected);
    state.changing=false;
}

bool MainWindow::updateSoundPanel(PanelData const& panel) {
    auto& state=settingsSound_;
    if (!state.ring || panel.flags!=69 || panel.rows.size()!=state.commands.size()) return false;
    const PanelCommand* toggle=nullptr;
    std::string original;
    for (auto const& cmd:panel.actions) {
        if (!cmd.confirm.empty() || !cmd.prompt.empty()) return false;
        if (cmd.action=="sound.select") original=cmd.key;
        if (cmd.action=="sound.fast") toggle=&cmd;
    }
    int selected=-1;
    for (size_t i=0;i<panel.rows.size();++i) {
        const auto& row=panel.rows[i];
        if (row.actions.empty()) return false;
        auto const& cmd=row.actions.front();
        if (cmd.key!=state.commands[i].key || cmd.action!="sound.select" ||
            !cmd.confirm.empty() || !cmd.prompt.empty()) return false;
        if (cmd.tone=="selected") selected=static_cast<int>(i);
    }
    if (selected<0 || !toggle || original.empty()) return false;
    state.original=original;
    state.toggle=*toggle;
    const int previous=state.selected;
    state.selected=selected;
    restoreSoundPanel();
    for (size_t i=0;i<state.names.size();++i)
        state.names[i].Text((static_cast<int>(i)==selected ? hstring(L"✓ "):hstring{})+
                            winrt::to_hstring(state.commands[i].label));
    if (previous!=selected) {
        movePreset(state.ring,state.columns,previous,selected);
        if (glassLayout()) paintPreset(state.ring);
    }
    state.comparison.present(state.compare,state.commands,original,selected,true);
    LibraryNote().Text(winrt::to_hstring(panel.note));
    return true;
}

void MainWindow::chooseSettingSound(int index) {
    auto& state=settingsSound_;
    if (!state.ring || index<0 || static_cast<size_t>(index)>=state.commands.size()) return;
    if (busy_ || index==state.selected) { restoreSoundPanel(); return; }
    const auto& cmd=state.commands[index];
    if (cmd.action=="sound.select" && cmd.confirm.empty() && cmd.prompt.empty())
        requestPanel(cmd.action,cmd.key);
}
}
