#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

void MainWindow::setupSound() {
    ChooseSound().Click([this](auto&&,auto&&) { openSound(false); });
    NowEffects().Click([this](auto&&,auto&&) { openSound(true); });
    SoundContent().ActualThemeChanged([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) self->refreshSoundMarks();
    });
    SoundOptions().Opened([this](auto&&,auto&&) {
        refreshSoundMarks();
        if (!offlineSmoke_) return;
        if (!compact_ || sound_.commands.size()!=14 || sound_.commands[2].key!="clear" ||
            sound_.confirmed!=0 || sound_.confirmedFast) ExitProcess(125);
        if (!stepPreset(false,0,Windows::System::VirtualKey::Down) || sound_.choice!=2) ExitProcess(134);
        SoundFast().IsOn(true);
    });
    SoundOptions().Closed([this](auto&&,auto&&) { ++sound_.generation; });
    SoundOriginal().Click([this](auto&&,auto&&) {
        chooseSound(sound_.comparison.destination);
    });
    SoundFast().Toggled([this](auto&&,auto&&) {
        if (!sound_.setting && SoundOptions().IsOpen()) requestSound("sound.fast",{},SoundFast().IsOn());
    });
}

void MainWindow::openSound(bool dock) {
    if (demo_ || LoginView().Visibility()==Visibility::Visible || (dock && !activePlayer())) return;
    if (SoundOptions().IsOpen()) { dismissSound(); return; }
    ++sound_.generation;
    sound_.dock=dock;
    sound_.comparison={};
    sound_.confirmed=-1;
    requestSound("sound");
}

void MainWindow::dismissSound() {
    ++sound_.generation;
    if (SoundOptions().IsOpen()) SoundOptions().Hide();
}

// Send commands on the same serial queue as playback. No history entry,
// secondary player or full-window modal is involved. Fast and preset
// changes are independent, so never replace a pending command with another.
void MainWindow::requestSound(std::string operation,std::string key,bool fast) {
    Request job;
    job.action=Action::Sound;
    job.index=sound_.generation;
    job.proof=++sound_.revision;
    job.operation=std::move(operation);
    job.item=std::move(key);
    job.at=fast ? 1:0;
    enqueue(std::move(job));
}

void MainWindow::chooseSound(int index) {
    if (index<0 || static_cast<size_t>(index)>=sound_.commands.size() || !SoundOptions().IsOpen()) return;
    const bool same=index==sound_.choice;
    showSoundChoice(index,SoundFast().IsOn());
    if (!same) requestSound("sound.select",sound_.commands[index].key);
}

void MainWindow::showSoundChoice(int index,bool fast,bool animate) {
    auto& state=sound_;
    if (index<0 || static_cast<size_t>(index)>=state.buttons.size()) return;
    state.setting=true;
    const auto& choice=state.commands[index];
    SoundTitle().Text(L"音效 · "+winrt::to_hstring(choice.label));
    SoundHint().Text(winrt::to_hstring(choice.hint));
    ToolTipService::SetToolTip(SoundHint(),box_value(SoundHint().Text()));
    state.comparison.present(SoundOriginal(),state.commands,state.original,index,index==state.confirmed);
    SoundFast().IsOn(fast);
    for (size_t i=0;i<state.buttons.size();++i) state.buttons[i].IsChecked(static_cast<int>(i)==index);
    if (index!=state.choice || !animate)
        movePreset(SoundRing(),2,animate ? state.choice:-1,index);
    state.choice=index;
    state.setting=false;
}

void MainWindow::displaySound(Request const& job, Result const& result) {
    if (result.signedOut) { showLogin(winrt::to_hstring(result.error)); return; }
    auto& state=sound_;
    if (job.index!=state.generation || LoginView().Visibility()==Visibility::Visible) return;
    if (state.dock ? !activePlayer() || TransportBar().Visibility()!=Visibility::Visible :
                        compact_ || AlbumView().Visibility()!=Visibility::Visible) {
        dismissSound();
        return;
    }
    const auto& panel=result.panel;
    int selected=-1;
    auto reset=std::find_if(panel.actions.begin(),panel.actions.end(),[](auto const& cmd) {
        return cmd.action=="sound.select";
    });
    auto fast=std::find_if(panel.actions.begin(),panel.actions.end(),[](auto const& cmd) {
        return cmd.action=="sound.fast";
    });
    bool valid=result.error.empty() && panel.flags==69 && reset!=panel.actions.end() && fast!=panel.actions.end();
    for (size_t i=0;valid && i<panel.rows.size();++i) {
        auto const& row=panel.rows[i];
        valid=!row.actions.empty() && row.actions.front().action=="sound.select";
        if (valid && row.actions.front().tone=="selected") selected=static_cast<int>(i);
    }
    valid=valid && selected>=0;
    if (valid) {
        state.confirmed=selected;
        state.confirmedFast=fast->arg==0;
    }
    // Keep the last confirmed settings for rollback, but do not move the
    // highlight backwards when several taps finish in quick succession.
    if (job.proof!=state.revision) return;
    if (!valid) {
        if (offlineSmoke_) ExitProcess(125);
        const auto error=result.error.empty() ? hstring(L"暂时无法读取音效"):winrt::to_hstring(result.error);
        if (SoundOptions().IsOpen()) {
            showSoundChoice(state.confirmed,state.confirmedFast);
            SoundHint().Text(error);
            ToolTipService::SetToolTip(SoundHint(),box_value(error));
        } else if (state.dock) {
            markUntil_=GetTickCount64()+3500;
            markResult_=error;
            renderTransport();
        } else PlayerStatus().Text(error);
        return;
    }

    const bool opening=job.operation=="sound";
    if (opening) {
        state.original=reset->key;
        state.commands.clear();
        for (auto const& row:panel.rows) state.commands.push_back(row.actions.front());
        if (state.buttons.empty()) {
            for (size_t i=0;i<state.commands.size();++i) {
                if (!(i%2)) {
                    RowDefinition row;
                    row.Height({34,GridUnitType::Pixel});
                    SoundChoices().RowDefinitions().Append(row);
                }
                auto const& command=state.commands[i];
                Primitives::ToggleButton button;
                button.Style(desk::style(usesGlass() ? L"GlassPreset":L"ShelfChoice"));
                button.HorizontalAlignment(HorizontalAlignment::Stretch);
                button.Padding({6,2,6,2});
                button.Height(34);
                button.VerticalAlignment(VerticalAlignment::Stretch);
                button.CornerRadius({16,16,16,16});
                StackPanel label;
                label.Orientation(Orientation::Horizontal);
                label.VerticalAlignment(VerticalAlignment::Center);
                label.Spacing(9);
                auto mark=presetMark();
                state.marks.push_back(mark);
                label.Children().Append(mark);
                TextBlock name;
                name.Text(winrt::to_hstring(command.label));
                name.FontSize(14);
                name.VerticalAlignment(VerticalAlignment::Center);
                name.MinWidth(63);
                label.Children().Append(name);
                button.Content(label);
                Automation::AutomationProperties::SetName(button,name.Text());
                ToolTipService::SetToolTip(button,box_value(winrt::to_hstring(command.hint)));
                Automation::AutomationProperties::SetHelpText(button,winrt::to_hstring(command.hint));
                Grid::SetColumn(button,static_cast<int>(i%2));
                Grid::SetRow(button,static_cast<int>(i/2));
                bindPresetKeys(button,false,i);
                button.Click([weak=get_weak(),i](auto&&,auto&&) {
                    if (auto self=weak.get()) self->chooseSound(static_cast<int>(i));
                });
                state.buttons.push_back(button);
                SoundChoices().Children().Append(button);
            }
        }
    }
    showSoundChoice(selected,state.confirmedFast,!opening);
    if (opening) {
        refreshSoundMarks();
        SoundOptions().ShowAt(state.dock ? toolAnchor(NowEffects()):ChooseSound());
    }

    if (offlineSmoke_ && !opening) {
        if (!compact_ || !activePlayer() || state.commands.size()!=14) ExitProcess(125);
        if (job.operation=="sound.fast" && job.at==1) {
            if (state.confirmed!=2 || !state.confirmedFast || !toolIndicators_.fast ||
                toolIndicators_.effect!=state.commands[2].label) ExitProcess(125);
            snapshot(L"minisound");
        } else if (job.operation=="sound.select" && job.item==state.original) {
            if (state.confirmed!=0 || !state.confirmedFast || !toolIndicators_.fast || !toolIndicators_.effect.empty()) ExitProcess(126);
            if (sound_.comparison.destination!=2) ExitProcess(162);
            SoundFast().IsOn(false);
        } else {
            if (state.confirmed!=0 || state.confirmedFast) ExitProcess(126);
            dismissSound();
            expandPlayer();
        }
    }
}
}
