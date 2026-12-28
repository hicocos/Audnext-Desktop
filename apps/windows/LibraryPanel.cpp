#include "pch.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <winrt/Microsoft.UI.Xaml.Automation.Peers.h>
#include <winrt/Windows.Data.Json.h>
#include <winrt/Windows.UI.Text.h>
#include "MainWindow.xaml.h"
#include "Interface.h"

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
std::string normalized(std::string text) {
    for (auto& c:text)
        if (c>='A' && c<='Z') c=static_cast<char>(c+'a'-'A');
    return text;
}
}
void MainWindow::filterTools(bool scroll, bool selecting) {
    if (toolGroups_.empty() || ToolFilter().Visibility()!=Visibility::Visible) return;
    const auto text=normalized(winrt::to_string(ToolFilter().Text()));
    const bool searching=text.find_first_not_of(" \r\n\t")!=std::string::npos;
    const bool all=searching && !selecting;
    if (!searching && std::none_of(toolGroups_.begin(),toolGroups_.end(),
        [this](auto const& group){return group.id==selectedGroup_;})) selectedGroup_=toolGroups_.front().id;
    auto matchesText=[&](std::string const& words) {
        size_t start=0;
        while ((start=text.find_first_not_of(" \r\n\t",start))!=std::string::npos) {
            const auto next=text.find_first_of(" \r\n\t",start);
            if (words.find(text.substr(start,next-start))==std::string::npos) return false;
            if (next==std::string::npos) break;
            start=next;
        }
        return true;
    };
    // Prefer a hit on a single action. A category name can qualify it
    // ("当前播放 片头"), but unrelated rows must not satisfy half each.
    auto rank=[&](auto const& group,auto const& item) {
        if (!searching || matchesText(item.words)) return 2;
        return matchesText(group.id+" "+item.words) ? 1:0;
    };
    int best=0;
    for (auto const& group:toolGroups_)
        for (auto const& item:group.commands) best=std::max(best,rank(group,item));
    auto hit=[&](auto const& group) {
        if (!best) return matchesText(group.words);
        return std::any_of(group.commands.begin(),group.commands.end(),[&](auto const& item){
            return rank(group,item)==best;
        });
    };
    int groups=static_cast<int>(std::count_if(toolGroups_.begin(),toolGroups_.end(),hit));
    soleTool_.reset();
    int found=0;
    for (auto& group:toolGroups_) {
        const bool visible=hit(group);
        const bool chosen=visible && (all ? groups==1:group.id==selectedGroup_);
        const bool expanded=visible && (chosen || all);
        group.first=nullptr;
        for (auto const& item:group.commands) {
            const bool show=visible && rank(group,item)==best;
            item.button.Visibility(show ? Visibility::Visible:Visibility::Collapsed);
            if (!show) continue;
            if (!group.first) group.first=item.button;
            if (expanded) {
                ++found;
                auto const& cmd=item.command;
                if (searching && found==1 && cmd.enter && cmd.confirm.empty() && cmd.prompt.empty()) soleTool_=cmd;
                else soleTool_.reset();
            }
        }
        group.tab.Visibility(visible ? Visibility::Visible : Visibility::Collapsed);
        group.tab.Style(desk::style(chosen ? L"NavSelected" : L"NavAction"));
        group.tab.Tag(box_value(chosen));
        group.tab.Height(41);
        group.tab.CornerRadius({20,20,20,20});
        group.tab.Padding({12,0,9,0});
        if (glassLayout()) group.tab.Background(desk::color(0,0));
        else group.tab.ClearValue(Control::BackgroundProperty());
        Automation::AutomationProperties::SetItemStatus(group.tab,chosen ? L"已选中":L"");
        group.card.Visibility(expanded ? Visibility::Visible:Visibility::Collapsed);
        if (expanded && group.grid) arrangePlayingSettings(group);
    }
    LibraryNote().Visibility(searching && groups ? Visibility::Visible:Visibility::Collapsed);
    if (searching && groups) {
        const auto help=soleTool_ ? L"个结果，按 Enter 打开，Esc 清除搜索":L"个结果，按 ↓ 选择，Esc 清除搜索";
        LibraryNote().Text(hstring(L"找到 "+std::to_wstring(found)+L" "+help));
    } else LibraryNote().Text(L"");
    ToolEmpty().Visibility(groups ? Visibility::Collapsed:Visibility::Visible);
    CategoryRail().Visibility(groups ? Visibility::Visible:Visibility::Collapsed);
    if (scroll) {
        LibraryScroll().ScrollToVerticalOffset(0);
        LibraryPlate().UpdateLayout();
        placeCategoryLens(selecting);
        paintLibrary();
    }
}

void MainWindow::appendCategory(PanelEntry const& row) {
    static constexpr const wchar_t* icons[] = {L"volume",L"bookmark",L"download",L"history",L"user-round",L"sun",L"book-open",L"headphones"};
    const bool standard=row.flags>=61 && row.flags<=68;
    Button tab;
    StackPanel entry;
    entry.Orientation(Orientation::Horizontal);
    entry.Spacing(10);
    entry.Children().Append(desk::icon(standard ? icons[row.flags-61] : L"bell"));
    TextBlock title;
    title.Text(winrt::to_hstring(row.title));
    title.TextTrimming(TextTrimming::CharacterEllipsis);
    title.MaxWidth(111);
    title.VerticalAlignment(VerticalAlignment::Center);
    entry.Children().Append(title);
    tab.Content(entry);
    desk::label(tab,title.Text());
    tab.Click([weak=get_weak(),id=row.title](auto&&,auto&&) {
        if (auto self=weak.get(); self && !self->busy_) self->chooseCategory(id);
    });
    auto arrows=[weak=get_weak()](auto&& sender,auto&& args) {
        if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
        if (auto self=weak.get(); self && !self->busy_ &&
            self->moveCategory(sender.template as<Button>(),args.Key())) args.Handled(true);
    };
    tab.KeyDown(arrows);
    tab.Loaded([weak=get_weak()](auto&& sender,auto&&) {
        if (auto self=weak.get(); self && unbox_value_or<bool>(sender.template as<Button>().Tag(),false)) {
            self->placeCategoryLens(false);
            self->paintLibrary();
        }
    });
    Categories().Children().Append(tab);
    Border card;
    StackPanel body;
    body.Spacing(9);
    TextBlock name;
    name.Text(title.Text());
    name.FontWeight({600});
    name.FontSize(readingSize(19));
    name.Margin({0,6,0,4});
    body.Children().Append(name);
    const bool playing=row.flags==68 && !row.actions.empty() && row.actions.front().action=="tools.now";
    if (playing) attachPlayingSettings(body,row.actions.front().key);
    else for (auto const& value : {row.info,row.detail}) {
        if (value.empty()) continue;
        TextBlock detail;
        detail.Style(desk::style(L"Note"));
        detail.TextWrapping(TextWrapping::Wrap);
        detail.Text(winrt::to_hstring(value));
        body.Children().Append(detail);
    }
    std::string words=row.title+" "+(standard?row.key:"")+" "+row.info+" "+row.detail;
    ToolGroup group{std::string{},card,nullptr,tab,row.title,{}};
    if (playing) {
        group.grid=Grid();
        group.grid.ColumnSpacing(9);
        group.grid.RowSpacing(9);
        group.grid.ColumnDefinitions().Append(ColumnDefinition{});
        group.grid.ColumnDefinitions().Append(ColumnDefinition{});
        group.grid.SizeChanged([weak=get_weak()](auto&& sender,auto&& args) {
            auto self=weak.get();
            if (!self || args.NewSize().Width==args.PreviousSize().Width) return;
            for (auto& entry:self->toolGroups_)
                if (entry.grid==sender) self->arrangePlayingSettings(entry);
        });
        body.Children().Append(group.grid);
    }
    for (auto const& cmd:row.actions) {
        words+=" "+cmd.label+" "+cmd.hint+" "+cmd.keywords;
        Button button;
        button.Style(desk::style(usesGlass() ? L"GlassMenu":L"PanelMenu"));
        Grid line;
        ColumnDefinition a,b,c;
        a.Width({42,GridUnitType::Pixel});
        c.Width({20,GridUnitType::Pixel});
        line.ColumnDefinitions().Append(a);
        line.ColumnDefinitions().Append(b);
        line.ColumnDefinitions().Append(c);
        line.ColumnSpacing(playing ? 8:13);
        Border plate;
        plate.Background(desk::color(0x23C8AB,33));
        plate.CornerRadius({10,10,10,10});
        plate.Height(42);
        auto glyph=desk::icon(cmd.icon.empty() ? hstring(L"settings") : winrt::to_hstring(cmd.icon),19);
        glyph.Foreground(desk::color(0x129986));
        plate.Child(glyph);
        plate.VerticalAlignment(VerticalAlignment::Center);
        line.Children().Append(plate);
        StackPanel copy;
        copy.VerticalAlignment(VerticalAlignment::Center);
        copy.Spacing(2);
        Grid::SetColumn(copy,1);
        TextBlock caption;
        caption.FontSize(readingSize(15));
        caption.FontWeight({600});
        caption.Text(winrt::to_hstring(cmd.label));
        caption.TextWrapping(TextWrapping::Wrap);
        copy.Children().Append(caption);
        if (!cmd.hint.empty()) {
            TextBlock info;
            info.Style(desk::style(L"Note"));
            info.Text(winrt::to_hstring(cmd.hint));
            info.TextWrapping(TextWrapping::Wrap);
            copy.Children().Append(info);
        }
        line.Children().Append(copy);
        auto arrow=desk::icon(L"chevron-right",15);
        arrow.Opacity(0.68);
        Grid::SetColumn(arrow,2);
        line.Children().Append(arrow);
        button.Content(line);
        button.MinHeight(playing ? 72:68);
        if (playing) {
            button.Padding({10,6,8,6});
            Automation::AutomationProperties::SetHelpText(button,winrt::to_hstring(cmd.hint));
        }
        button.KeyDown(arrows);
        styleCommand(button,plate,arrow,cmd.badge);
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(button,caption.Text());
        button.Click([weak=get_weak(),cmd](auto&&,auto&&){
            if (auto self=weak.get(); self && !self->busy_) self->pickTool(cmd);
        });
        if (playing) group.grid.Children().Append(button);
        else body.Children().Append(button);
        group.commands.push_back({normalized(cmd.label+" "+cmd.hint+" "+cmd.keywords),button,cmd});
    }
    card.Child(body);
    group.words=normalized(std::move(words));
    toolGroups_.push_back(std::move(group));
    LibraryRows().Children().Append(card);
}

void MainWindow::findTool(hstring const& query) {
    if (busy_ || ToolFilter().Visibility()!=Visibility::Visible) return;
    ToolFilter().Text(query);
    ToolFilter().Focus(FocusState::Keyboard);
    ToolFilter().SelectAll();
}

void MainWindow::pickTool(PanelCommand const& command) {
    if (busy_ || ToolFilter().Visibility()!=Visibility::Visible) return;
    toolFocus_={command.action,command.arg};
    performPanel(command);
}

void MainWindow::sizeSettingsSearch() {
    const bool narrow=LibraryPlate().ActualWidth()>0 && LibraryPlate().ActualWidth()<610;
    ToolFilter().Width(narrow ? 165:248);
    TransferQuery().Width(narrow ? 165:248);
    TransferQuery().PlaceholderText(narrow ? L"搜索本机下载":L"搜索本机下载  Ctrl+F");
    ToolFilter().PlaceholderText(narrow ? L"查找设置":L"查找设置和功能  Ctrl+K");
}

void MainWindow::setupLibrary() {
    LibraryPlate().SizeChanged([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) {
            self->sizeSettingsSearch();
            if (self->usesGlass() && self->LibraryOverlay().Visibility()==Visibility::Visible)
                self->glassPopup(self->LibraryPlate(),true);
        }
    });
    setupTransferSearch();
    watchSearch(ToolFilter(),[this]{ filterTools(true); });
    for (auto const& key:{SuggestPlayback(),SuggestSound(),SuggestStyle(),SuggestStorage(),ClearTools()})
        key.Click([weak=get_weak()](auto&& sender,auto&&) {
            auto self=weak.get();
            if (!self) return;
            auto suggestion=sender.template as<Button>();
            self->findTool(suggestion==self->ClearTools() ? hstring{}:unbox_value_or<hstring>(suggestion.Content(),hstring{}));
        });
    auto scrolled=[weak=get_weak()](auto&&,auto&& args) {
        if (auto self=weak.get(); self && self->usesGlass()) {
            self->clearReflection();
            if (!args.IsIntermediate()) self->paintLibrary();
        }
    };
    CategoryRail().ViewChanged(scrolled);
    LibraryScroll().ViewChanged(scrolled);
    ToolFilter().KeyDown([this](auto&&,auto&& args) {
        if (composing_) return;
        using Key=Windows::System::VirtualKey;
        if (busy_ || (args.Key()!=Key::Enter && args.Key()!=Key::Down)) return;
        if (ToolEmpty().Visibility()==Visibility::Visible) {
            SuggestPlayback().Focus(FocusState::Keyboard);
            args.Handled(true);
            return;
        }
        if (args.Key()==Key::Enter && soleTool_) {
            args.Handled(true);
            pickTool(*soleTool_);
            return;
        }
        for (auto const& group : toolGroups_) {
            if (group.first && group.card.Visibility()==Visibility::Visible) {
                group.first.Focus(FocusState::Keyboard);
                args.Handled(true);
                break;
            }
        }
    });
    TransferButton().Click([this](auto&&,auto&&) {
        requestPanel(currentSection()==AUD_LISTENING ? "recent" : "transfers");
    });
    DiscoverButton().Click([this](auto&&,auto&&) { requestPanel("discover"); });
    ShuffleDiscovery().Click([this](auto&&,auto&&) {
        if (discovering() && !busy_ && ReloadButton().IsEnabled() && discoverTab_==0) {
            if (Next().IsEnabled()) request(index_+1);
            else request(0,false,true);
        }
    });
    ReadingTools().Click([this](auto&&,auto&&) { requestPanel("tools"); });
    Bookmarks().Click([this](auto&&,auto&&) { requestPanel("marks"); });
    MoreTools().Click([this](auto&&,auto&&) { requestPanel("album.tools"); });
    InboxButton().Click([this](auto&&, auto&&) {
        requestPanel(announcementFirst_ ? "inbox.announcement" : "inbox");
    });
    LibraryBack().Click([this](auto&&,auto&&) {
        if (!busy_ && LibraryOverlay().Visibility()==Visibility::Visible &&
            LibraryBack().Visibility()==Visibility::Visible) requestPanel("panel.back");
    });
    LibraryClose().Click([this](auto&&,auto&&) {
        if (batchActive_) {
            stopBatch_=true;
            LibraryClose().Content(box_value(hstring(L"正在停止…")));
        } else if (!busy_) closeLibrary(true);
    });
    LibraryOverlay().KeyDown([this](auto&&, auto&& args) {
        if (composing_) return;
        if (args.Key() == Windows::System::VirtualKey::Escape && (!busy_ || batchActive_)) {
            args.Handled(true);
            if (movingBook_) {
                auto grip=listHandles_[*movingBook_].grip;
                cancelListMove();
                grip.ReleasePointerCaptures();
                return;
            }
            if (transferSearch_ && !TransferQuery().Text().empty()) {
                TransferQuery().Text(L"");
                TransferQuery().Focus(FocusState::Keyboard);
                findTransfers();
                return;
            }
            if (ToolFilter().Visibility()==Visibility::Visible && !ToolFilter().Text().empty()) {
                ToolFilter().Text(L"");
                ToolFilter().Focus(FocusState::Keyboard);
                return;
            }
            if (batchActive_) {
                stopBatch_=true;
                LibraryClose().Content(box_value(hstring(L"正在停止…")));
            } else closeLibrary(true);
        }
    });
}
void MainWindow::openSettings(std::string action) {
    if (busy_ || demo_ || LibraryOverlay().Visibility()==Visibility::Visible) return;
    settingsFromMini_=compact_;
    if (compact_) setCompact(false);
    requestPanel(std::move(action));
}

// A shelf player may be playing A while the user reads the details of B.
// Only use the detail controls when the displayed album follows A.
void MainWindow::openPlayerTool(PanelData const& data) {
    const bool album=!settingsFromMini_ && follows_ && AlbumView().Visibility()==Visibility::Visible;
    if (!activePlayer() || !transportRate_.token || data.next!=std::to_string(transportRate_.token) ||
        (album && data.value<3 && transportRate_.token!=selectionRate_.token)) {
        LibraryNote().Visibility(Visibility::Visible);
        LibraryNote().Text(L"播放内容已变化，请重新打开“我的收听”");
        return;
    }
    closeLibrary(true);
    if (data.value==4) { setCompact(true); return; }
    Root().UpdateLayout();
    switch (data.value) {
    case 1: openRates(!album); break;
    case 2:
        if (album) presentRule(rule_,0);
        else readPlayingSkip();
        break;
    case 3: SleepOptions().ShowAt(album ? SleepButton():toolAnchor(NowTimer())); break;
    case 5: openSound(!album); break;
    case 6: VolumeOptions().ShowAt(album ? VolumeButton():toolAnchor(NowVolume())); break;
    }
}

void MainWindow::closeLibrary(bool restoreMini) {
    const bool goBack=restoreMini && settingsFromMini_;
    revealSettingsPage(false,false,false);
    settingsFromMini_=false;
    settingsSound_={};
    miniLayouts_.clear();
    materialControls_.clear();
    nowSettings_={};
    detachReadingScale();
    clearTransferView();
    finishTransferSearch();
    batchActive_=stopBatch_=false;
    LibraryClose().Content(box_value(hstring(L"完成")));
    if (accessTicket_) {
        Request cancel;
        cancel.action=Action::Panel;
        cancel.operation="access.cancel";
        cancel.at=accessTicket_;
        accessTicket_=0;
        enqueue(std::move(cancel));
    }
    toolGroups_.clear();
    ToolEmpty().Visibility(Visibility::Collapsed);
    soleTool_.reset();
    settingCards_.clear();
    settings_.clear();
    selectedGroup_.clear();
    toolFocus_={};
    Categories().Children().Clear();
    CategoryRail().Visibility(Visibility::Collapsed);
    LibraryNote().Visibility(Visibility::Visible);
    ToolSearchWell().Visibility(Visibility::Collapsed);
    ToolFilter().Visibility(Visibility::Collapsed);
    ToolFilter().Text(L"");
    lastTransferTab_=-1;
    LibraryOverlay().Visibility(Visibility::Collapsed);
    LibraryPlate().MaxHeight(740);
    LibraryBack().Visibility(Visibility::Collapsed);
    LibraryRows().Children().Clear();
    LibraryTitle().Text(L"");
    LibraryNote().Text(L"");
    LibraryWait().IsActive(false);
    Workspace().IsHitTestVisible(true);
    TransportBar().IsHitTestVisible(true);
    badgeDelay_ = 0;
    if (std::exchange(localAlbumRemoved_,false) && !busy_ && AlbumView().Visibility()==Visibility::Visible) leaveAlbum();
    if (downloadsEdited_ && !busy_ && currentSection()==AUD_DOWNLOADS &&
        BrowserView().Visibility()==Visibility::Visible) request(index_);
    if (recordsEdited_ && !busy_ && (currentSection()==AUD_LISTENING || currentSection()==AUD_HOME) &&
        BrowserView().Visibility()==Visibility::Visible) request(0,false,true);
    downloadsEdited_=false;
    recordsEdited_=false;
    if (goBack && activePlayer()) setCompact(true);
}
void MainWindow::updateBadge(PanelData const& data) {
    announcementFirst_ = data.value == 0 && data.flags != 0;
    InboxBadge().Text(data.value ? winrt::to_hstring(data.title) : hstring(L"消息"));
    NoticeDot().Visibility(announcementFirst_ ? Visibility::Visible : Visibility::Collapsed);
    InboxBadge().Tag(box_value(true));
}
void MainWindow::clearTransferView() {
    ++transferGeneration_;
    boardImages_.clear();
    cancelListMove();
    listHandles_.clear();
    firstBoardAction_=nullptr;
    {
        std::lock_guard lock{mutex_};
        std::erase_if(coversPending_,[](auto const& r){return r.operation=="paper";});
    }
    transferView_.reset();
    transferMeters_.clear();
    transferTotals_.clear();
    currentTransferTab_=nullptr;
    transferSeal_.reset();
    transferMenuOpen_=false;
}

void MainWindow::materialChoices(StackPanel const& body, PanelEntry const& row) {
    Grid styles,options;
    for (auto const& pair : {styles,options}) {
        pair.ColumnSpacing(12);
        pair.ColumnDefinitions().Append(ColumnDefinition{});
        pair.ColumnDefinitions().Append(ColumnDefinition{});
    }
    const bool mini=row.flags==74;
    const bool dark=LibraryPlate().ActualTheme()==ElementTheme::Dark;
    for (auto const& cmd:row.actions) {
        if (cmd.action=="appearance.material" || (mini && cmd.action=="mini.line")) {
            const bool liquid=cmd.arg==0;
            const bool selected=cmd.tone=="selected";
            Button choice;
            choice.Style(desk::style(L"PanelChoice"));
            choice.HorizontalAlignment(HorizontalAlignment::Stretch);
            choice.HorizontalContentAlignment(HorizontalAlignment::Stretch);
            choice.CornerRadius({17,17,17,17});
            choice.Padding({6,6,6,8});
            choice.BorderThickness({2,2,2,2});
            if (selected) choice.BorderBrush(desk::color(dark ? 0x5FD9BC:0x08786B));
            StackPanel card;
            card.Spacing(6);
            Border frame;
            frame.CornerRadius({11,11,11,11});
            frame.Height(mini ? 101:74);
            if (mini) frame.MaxWidth(287);
            Image preview;
            preview.Stretch(mini ? Media::Stretch::Uniform:Media::Stretch::UniformToFill);
            auto update=[liquid,mini](Image const& view, bool night) {
                std::wstring path=L"ms-appx:///";
                path+=mini ? (liquid ? L"MiniWide":L"MiniLine"):(liquid ? L"Liquid":L"Classic");
                path+=night ? L"Night.png":L"Day.png";
                view.Source(Media::Imaging::BitmapImage(Windows::Foundation::Uri(hstring(path))));
            };
            if (mini && row.at==1) preview.RequestedTheme(ElementTheme::Dark);
            update(preview,dark || (mini && row.at==1));
            preview.ActualThemeChanged([update](auto&& sender,auto&&) {
                auto image=sender.template as<Image>();
                update(image,image.ActualTheme()==ElementTheme::Dark);
            });
            if (liquid && !mini) {
                Grid art;
                art.Children().Append(preview);
                // The image and its local sample must have the same
                // arranged bounds, including a wrapped or resized sheet.
                Border lens;
                lens.Width(0);
                lens.Height(0);
                lens.HorizontalAlignment(HorizontalAlignment::Left);
                lens.VerticalAlignment(VerticalAlignment::Top);
                lens.IsHitTestVisible(false);
                lens.RenderTransform(Media::TranslateTransform{});
                Automation::AutomationProperties::SetAccessibilityView(lens,Automation::Peers::AccessibilityView::Raw);
                art.Children().Append(lens);
                frame.Child(art);
                materialSample_=winrt::make_weak(choice);
                sampleLight_=winrt::make_weak(lens);
            } else frame.Child(preview);
            card.Children().Append(frame);
            Grid footer;
            footer.Margin({8,0,7,0});
            TextBlock title;
            title.Text(mini ? winrt::to_hstring(cmd.label):hstring(liquid ? L"液态玻璃":L"经典"));
            title.FontSize(14);
            title.FontWeight({600});
            footer.Children().Append(title);
            FontIcon state;
            state.Glyph(selected ? L"\uE73E":L"\uEA3A");
            state.FontSize(18);
            state.HorizontalAlignment(HorizontalAlignment::Right);
            state.Foreground(desk::color(dark ? 0x5FD9BC:0x08786B,selected ? 255:100));
            footer.Children().Append(state);
            card.Children().Append(footer);
            choice.Content(card);
            desk::label(choice,title.Text());
            Automation::AutomationProperties::SetItemStatus(choice,selected ? L"已选中":L"");
            if (mini) miniLayouts_.push_back({choice,preview,state});
            else materialControls_.emplace_back(cmd,choice);
            if (mini || !selected) choice.Click([weak=get_weak(),cmd,mini](auto&&,auto&&) {
                auto self=weak.get();
                if (!self || self->busy_ || (mini && self->singleLine_==(cmd.arg==1))) return;
                self->performPanel(cmd);
            });
            choice.KeyDown([weak=get_weak(),mini](auto&&,auto&& event) {
                if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
                using Key=Windows::System::VirtualKey;
                auto self=weak.get();
                if (!self || self->busy_) return;
                const bool last=event.Key()==Key::Right || event.Key()==Key::End;
                if (!last && event.Key()!=Key::Left && event.Key()!=Key::Home) return;
                event.Handled(true);
                if (mini && self->miniLayouts_.size()==2) {
                    self->miniLayouts_[last].key.Focus(FocusState::Keyboard);
                    if (self->singleLine_!=last) self->requestPanel("mini.line",{},{},last ? 1:0);
                } else if (!mini) {
                    for (auto const& [option,control]:self->materialControls_) {
                        if (option.action!="appearance.material" || option.arg!=(last ? 1:0)) continue;
                        control.Focus(FocusState::Keyboard);
                        if (option.tone!="selected") self->performPanel(option);
                        break;
                    }
                }
            });
            Grid::SetColumn(choice,liquid?0:1);
            styles.Children().Append(choice);
        } else {
            const bool reduceTransparency=cmd.action=="appearance.transparency";
            Grid line;
            line.Margin({5,0,5,0});
            TextBlock label;
            label.VerticalAlignment(VerticalAlignment::Center);
            label.Text(reduceTransparency ? L"降低透明度":L"减弱动效");
            label.FontSize(readingSize(13));
            line.Children().Append(label);
            ToggleSwitch toggle;
            toggle.OnContent(box_value(hstring{}));
            toggle.OffContent(box_value(hstring{}));
            toggle.HorizontalAlignment(HorizontalAlignment::Right);
            toggle.MinWidth(0);
            toggle.IsOn(cmd.arg==0);
            desk::label(toggle,label.Text());
            materialControls_.emplace_back(cmd,toggle);
            label.Margin({0,0,56,0});
            label.TextWrapping(TextWrapping::Wrap);
            label.Tapped([weak=get_weak(),source=winrt::make_weak(toggle)](auto&&,auto&& event) {
                auto self=weak.get();
                auto key=source.get();
                if (self && !self->busy_ && key && key.IsLoaded() && key.IsEnabled()) {
                    key.IsOn(!key.IsOn());
                    event.Handled(true);
                }
            });
            toggle.Toggled([weak=get_weak(),cmd](auto&& sender,auto&&) {
                auto view=sender.template as<ToggleSwitch>();
                if (view.IsOn()==(cmd.arg==0)) return;
                if (auto self=weak.get(); self && !self->busy_) self->performPanel(cmd);
                else view.IsOn(cmd.arg==0);
            });
            line.Children().Append(toggle);
            Border face;
            face.HorizontalAlignment(HorizontalAlignment::Right);
            face.VerticalAlignment(VerticalAlignment::Center);
            face.IsHitTestVisible(false);
            face.Visibility(Visibility::Collapsed);
            Automation::AutomationProperties::SetAccessibilityView(face,Automation::Peers::AccessibilityView::Raw);
            line.Children().Append(face);
            bindSwitch(toggle,face);
            Grid::SetColumn(line,reduceTransparency?0:1);
            options.Children().Append(line);
        }
    }
    body.Children().Append(styles);
    if (mini) { refreshMiniLayouts(); return; }
    if (!(aud_material_flags()&(AUD_MATERIAL_CLASSIC|AUD_MATERIAL_OPAQUE)) && !usesGlass()) {
        TextBlock explanation;
        explanation.Style(desk::style(L"Note"));
        explanation.Text(L"系统已限制透明效果，当前显示实色背景。");
        explanation.TextWrapping(TextWrapping::Wrap);
        body.Children().Append(explanation);
    }
    if (options.Children().Size()) body.Children().Append(options);
}

void MainWindow::renderLibrary(PanelData const& data,bool returning) {
    const bool account=data.flags==21 && !data.rows.empty() && data.rows.front().flags==21;
    if (data.flags==21) showIdentity(account ? data.rows.front().title:std::string{},data.picture);
    LibraryPlate().MaxHeight(account ? 604:740);
    const bool opening=LibraryOverlay().Visibility()!=Visibility::Visible;
    const bool change=!opening && LibraryTitle().Text()!=winrt::to_hstring(data.title) &&
        (returning || data.flags==61 || !data.previous.empty());
    auto scope=data.reading ? data.reading->kind:std::string(data.transfers ? "transfers":"");
    const bool searchable=data.transfers || std::any_of(data.actions.begin(),data.actions.end(),
        [](auto const& c){return c.tone=="search";});
    const bool sameScope=scope==boardScope_;
    const bool editingQuery=searchable && sameScope && transferSearch_ && TransferQuery().FocusState()!=FocusState::Unfocused;
    clearTransferView();
    if (!searchable || !sameScope) finishTransferSearch();
    if (!sameScope) lastTransferTab_=-1;
    boardScope_=scope;
    Workspace().IsHitTestVisible(false);
    TransportBar().IsHitTestVisible(false);
    LibraryOverlay().Visibility(Visibility::Visible);
    if (settingsFromMini_ && !batchActive_) LibraryClose().Content(box_value(hstring(L"回到小窗")));
    LibraryBack().Visibility(data.previous.empty() ? Visibility::Collapsed : Visibility::Visible);
    if (!data.previous.empty()) {
        auto target = hstring(L"返回") + winrt::to_hstring(data.previous);
        ToolTipService::SetToolTip(LibraryBack(),box_value(target + L"  (Alt+←)"));
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(LibraryBack(),target);
    }
    toolGroups_.clear();
    ToolEmpty().Visibility(Visibility::Collapsed);
    soleTool_.reset();
    settingCards_.clear();
    settings_.clear();
    settingsSound_={};
    miniLayouts_.clear();
    materialControls_.clear();
    nowSettings_={};
    detachReadingScale();
    settingRows_=data.rows.size();
    const bool tools=data.flags==61;
    Categories().Children().Clear();
    CategoryRail().Visibility(tools ? Visibility::Visible : Visibility::Collapsed);
    LibraryNote().Visibility(Visibility::Visible);
    ToolSearchWell().Visibility(tools ? Visibility::Visible : Visibility::Collapsed);
    ToolFilter().Visibility(ToolSearchWell().Visibility());
    const bool appearance=data.flags==21 || data.flags==22 || std::any_of(data.rows.begin(),data.rows.end(),[](auto const& row) {
        return row.flags>=70 && row.flags<=74;
    });
    sizeSettingsSearch();
    LibraryTitle().Text(winrt::to_hstring(data.title));
    LibraryNote().Text(winrt::to_hstring(data.note));
    LibraryRows().Children().Clear();
    auto appendActions = [this](StackPanel const& target, auto const& commands, double available = 535.0, bool card = false) {
        const double width=Root().ActualWidth();
        available=(std::max)(160.0,(std::min)(available+65.0,width>0 ? width-165.0 : 570.0));
        Button first{nullptr};
        StackPanel line{nullptr};
        double used = 0;
        bool tabs = false;
        for (auto const& cmd : commands) {
            const bool tab=cmd.tone=="tab" || cmd.tone=="activeTab";
            if (tabs && !tab) line=nullptr;
            tabs=tab;
            Button b;
            if (!first) first=b;
            auto style = cmd.tone=="remove" ? L"PanelRemove" : (cmd.tone=="selected" || cmd.tone=="activeTab") ? L"PanelSelected" :
                cmd.tone=="primary" ? L"CallToAction" : usesGlass() ? L"GlassChoice" : card ? L"PanelChoice" : L"SoftAction";
            b.Style(desk::style(style));
            if (usesGlass()) b.CornerRadius({17,17,17,17});
            b.Padding({11,5,11,5});
            b.MaxWidth(available);
            auto title=winrt::to_hstring(cmd.label);
            StackPanel body;
            body.Orientation(Orientation::Horizontal);
            body.Spacing(6);
            if (!cmd.icon.empty()) body.Children().Append(desk::icon(winrt::to_hstring(cmd.icon),15));
            TextBlock label;
            label.Text(title);
            label.FontSize(14);
            label.MaxWidth(available-(cmd.icon.empty()?26:47));
            label.TextTrimming(TextTrimming::CharacterEllipsis);
            body.Children().Append(label);
            b.Content(body);
            if (!cmd.confirm.empty()) Automation::AutomationProperties::SetHelpText(b,winrt::to_hstring(cmd.confirm));
            Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(b,title);
            b.Click([weak=get_weak(), cmd](auto&&,auto&&) {
                if (auto self=weak.get()) self->performPanel(cmd);
            });
            auto w = 38.0 + 14.0 * title.size() + (cmd.icon.empty()?0:21);
            if (!line || used + w > available) {
                line = StackPanel();
                line.Orientation(Orientation::Horizontal);
                line.Spacing(8);
                target.Children().Append(line);
                used = 0;
            }
            line.Children().Append(b);
            used += w;
        }
        return first;
    };
    if (data.reading) {
        buildReading(data);
    } else if (data.transfers) {
        buildTransfers(data);
    } else if (account) {
        auto const& user=data.rows.front();
        Border card;
        card.Style(desk::style(usesGlass() ? L"GlassCard":L"PanelCard"));
        settingCards_.push_back(card);
        Grid profile;
        profile.ColumnSpacing(14);
        ColumnDefinition photoColumn, nameColumn, controlsColumn;
        photoColumn.Width({64,GridUnitType::Pixel});
        controlsColumn.Width({1,GridUnitType::Auto});
        profile.ColumnDefinitions().Append(photoColumn);
        profile.ColumnDefinitions().Append(nameColumn);
        profile.ColumnDefinitions().Append(controlsColumn);
        Border frame;
        frame.Style(desk::style(L"PanelHighlight"));
        frame.Padding({});
        frame.Height(64);
        frame.CornerRadius({32,32,32,32});
        if (data.picture.empty()) {
            auto icon=desk::icon(L"user-round",32);
            icon.Style(desk::style(L"ProfileGlyph"));
            frame.Child(icon);
        } else {
            Image photo;
            photo.Stretch(Media::Stretch::UniformToFill);
            frame.Child(photo);
            showImage(photo,data.picture);
        }
        profile.Children().Append(frame);
        StackPanel labels,commands;
        labels.VerticalAlignment(VerticalAlignment::Center);
        labels.Spacing(4);
        TextBlock name,role;
        name.Style(desk::style(L"ProfileName"));
        name.FontSize(readingSize(19));
        name.Text(winrt::to_hstring(user.title));
        name.IsTextSelectionEnabled(true);
        role.Style(desk::style(L"TransferAccent"));
        role.Text(winrt::to_hstring(user.info));
        labels.Children().Append(name);
        labels.Children().Append(role);
        Grid::SetColumn(labels,1);
        profile.Children().Append(labels);
        commands.VerticalAlignment(VerticalAlignment::Center);
        commands.Spacing(6);
        const bool narrow=Root().ActualWidth()<694;
        appendActions(commands,data.actions,narrow ? 140:258,true);
        Grid::SetColumn(commands,2);
        profile.Children().Append(commands);
        card.Child(profile);
        LibraryRows().Children().Append(card);
    } else if (!data.picture.empty()) {
        const auto side=data.flags==22 ? 186.0 : 78.0;
        StackPanel profile,commands;
        profile.Orientation(Orientation::Horizontal);
        profile.Spacing(18);
        Border frame;
        frame.Width(side);
        frame.Height(side);
        auto rounding=data.flags==22 ? 12.0 : side/2;
        frame.CornerRadius({rounding,rounding,rounding,rounding});
        Image photo;
        frame.Child(photo);
        profile.Children().Append(frame);
        commands.VerticalAlignment(VerticalAlignment::Center);
        commands.Spacing(8);
        appendActions(commands,data.actions,515.0-side);
        profile.Children().Append(commands);
        LibraryRows().Children().Append(profile);
        showImage(photo,data.picture);
    } else if (data.flags==69) buildSoundPanel(data);
    else appendActions(LibraryRows(), data.actions);
    bool plotted = false;
    for (auto const& row : data.rows) {
        if (account && row.flags==21) continue;
        if (data.flags==69 || data.transfers || data.reading) break;
        if (data.flags==75) { addTransferRow(row); continue; }
        if ((data.flags==31 || data.flags==32) && row.flags==data.flags) {
            if (plotted) continue;
            plotted = true;
            Grid calendar;
            const bool hours=data.flags==32;
            const int columns=hours ? 6 : 7;
            calendar.ColumnSpacing(6);
            calendar.RowSpacing(6);
            const wchar_t* labels[]{L"一",L"二",L"三",L"四",L"五",L"六",L"日"};
            for (int col=0;col<columns;++col) {
                calendar.ColumnDefinitions().Append(ColumnDefinition());
                if (!hours) {
                    TextBlock day;
                    day.Text(labels[col]);
                    day.Opacity(0.7);
                    day.HorizontalAlignment(HorizontalAlignment::Center);
                    Grid::SetColumn(day,col);
                    calendar.Children().Append(day);
                }
            }
            int slot=hours ? 0 : columns+static_cast<int>(data.value);
            for (auto const& mark:data.rows) {
                if (mark.flags!=data.flags) continue;
                Button day;
                day.HorizontalAlignment(HorizontalAlignment::Stretch);
                day.CornerRadius({8,8,8,8});
                day.Padding({1,4,1,4});
                day.MinWidth(0);
                auto shade=mark.at>0 ? Windows::UI::Color{static_cast<uint8_t>(28+mark.at*91/100),14,161,138} :
                    Windows::UI::Color{17,107,124,144};
                day.Background(Microsoft::UI::Xaml::Media::SolidColorBrush(shade));
                TextBlock label;
                label.Text(winrt::to_hstring(mark.title)+L"\n"+winrt::to_hstring(mark.info));
                label.TextAlignment(TextAlignment::Center);
                label.FontSize(12);
                day.Content(label);
                auto detail=winrt::to_hstring(mark.detail);
                ToolTipService::SetToolTip(day,box_value(detail));
                day.Click([weak=get_weak(),detail](auto&&,auto&&) {
                    if (auto window=weak.get()) window->LibraryNote().Text(detail);
                });
                Grid::SetColumn(day,slot%columns);
                Grid::SetRow(day,slot/columns);
                calendar.Children().Append(day);
                ++slot;
            }
            for (int i=0;i<(slot+columns-1)/columns;++i) {
                RowDefinition r;
                r.Height({1,GridUnitType::Auto});
                calendar.RowDefinitions().Append(r);
            }
            LibraryRows().Children().Append(calendar);
            continue;
        }
        if (tools) { appendCategory(row); continue; }
        Border card;
        card.Style(desk::style(row.flags==1 ? L"PanelHighlight" : usesGlass() ? L"GlassCard":L"PanelCard"));
        if (appearance && row.flags!=1) settingCards_.push_back(card);
        StackPanel content;
        content.Spacing(8);
        auto text = [&](std::string const& value, double size, double opacity) {
            if (value.empty()) return;
            TextBlock field;
            if (account && size<16) field.Style(desk::style(L"Note"));
            field.Text(winrt::to_hstring(value));
            field.TextWrapping(TextWrapping::Wrap);
            field.IsTextSelectionEnabled(true);
            field.FontSize(readingSize(size));
            if (size>=16) field.FontWeight({600});
            field.Opacity(account ? 1.:opacity);
            content.Children().Append(field);
        };
        if (appendPreference(content,row) || appendReadingScale(content,row)) {
            card.Child(content);
            LibraryRows().Children().Append(card);
            continue;
        }
        if (!row.emblem.empty()) {
            Grid header;
            header.ColumnSpacing(10);
            ColumnDefinition icon,details,tail;
            icon.Width({18,GridUnitType::Pixel});
            tail.Width({1,GridUnitType::Auto});
            header.ColumnDefinitions().Append(icon);
            header.ColumnDefinitions().Append(details);
            header.ColumnDefinitions().Append(tail);
            auto glyph=desk::icon(winrt::to_hstring(row.emblem));
            glyph.Style(desk::style(L"ProfileGlyph"));
            header.Children().Append(glyph);
            TextBlock title;
            title.Style(desk::style(L"ProfileName"));
            title.Text(winrt::to_hstring(row.title));
            title.FontSize(readingSize(16));
            title.FontWeight({600});
            title.IsTextSelectionEnabled(true);
            title.TextWrapping(TextWrapping::Wrap);
            Grid::SetColumn(title,1);
            header.Children().Append(title);
            content.Children().Append(header);
            if (row.state==0 && row.fraction>=0) {
                TextBlock value;
                value.Style(desk::style(L"Note"));
                value.Text(winrt::to_hstring(row.info));
                Grid::SetColumn(value,2);
                header.Children().Append(value);
                ProgressBar progress;
                progress.Maximum(10000);
                progress.Value(row.fraction);
                progress.Height(4);
                Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(progress,L"已收听 · " + title.Text());
                content.Children().Append(progress);
            } else text(row.info,13,0.77);
        } else {
            text(row.title,16,1);
            text(row.info,13,0.77);
        }
        text(row.detail,14,1);
        if (row.flags==70 || row.flags==74) materialChoices(content,row);
        else appendActions(content,row.actions,535.0,true);
        card.Child(content);
        LibraryRows().Children().Append(card);
    }
    if (tools) filterTools(false);
    LibraryScroll().UpdateLayout();
    LibraryScroll().ScrollToVerticalOffset(static_cast<double>(data.offset));
    placeCategoryLens(false);
    if (opening || change) revealSettingsPage(opening,returning,true);
    paintLibrary();
    if (tools && !data.offset) revealCategory(1);
    if (tools) {
        auto restore=std::exchange(toolFocus_,std::pair<std::string,int64_t>{});
        for (auto const& group:toolGroups_) {
            if (group.card.Visibility()!=Visibility::Visible) continue;
            for (auto const& item:group.commands) {
                if (item.command.action!=restore.first || item.command.arg!=restore.second ||
                    item.button.Visibility()!=Visibility::Visible) continue;
                item.button.Focus(FocusState::Keyboard);
                item.button.StartBringIntoView();
                return;
            }
        }
        ToolFilter().Focus(FocusState::Programmatic);
    } else if (editingQuery) {
        // Keep the live editor and its marked text, selection and caret.
    } else if ((data.transfers || data.reading) && currentTransferTab_ && !data.offset) {
        currentTransferTab_.Focus(FocusState::Programmatic);
    } else LibraryClose().Focus(FocusState::Programmatic);
    if (!data.transfers && !data.reading) lastTransferTab_=-1;
}

winrt::fire_and_forget MainWindow::performPanel(PanelCommand command) {
    auto lifetime=get_strong();
    if (busy_) co_return;
    try {
        if (command.action=="avatar.choose") {
            auto path = chooseLocalFile(true);
            if (path.empty() || LibraryOverlay().Visibility()!=Visibility::Visible || busy_) co_return;
            Request job;
            job.action=Action::Panel;
            job.operation=command.action;
            job.item=command.key;
            job.path=std::move(path);
            LibraryWait().IsActive(true);
            LibraryRows().IsHitTestVisible(false);
            busy_=true;
            enqueue(std::move(job));
            co_return;
        }
        if (!command.confirm.empty() || !command.prompt.empty()) {
            ContentDialog dialog;
            dialog.XamlRoot(Root().XamlRoot());
            dialog.Title(box_value(winrt::to_hstring(command.label)));
            dialog.CloseButtonText(L"取消");
            dialog.PrimaryButtonText(L"确认");
            TextBox input;
            PasswordBox password, code, confirmation;
            bool reset = command.action=="access.recover";
            bool wallet = command.action=="access.wallet";
            bool publicCode = command.action=="access.preview";
            const bool registering = command.action=="access.register";
            const bool preparing = command.action=="access.prepare" || command.action=="access.existing";
            const bool emailCode = registering && command.key=="email";
            const int needs = preparing && command.key.size()==1 ? command.key.front()-'0' : 0;
            bool changing = command.action=="account.password" || reset || registering;
            bool binding = command.action=="account.telegram.bind" || publicCode;
            bool renewal = command.action=="points.preview" || publicCode;
            bool verifying = command.action=="account.email.verify" || renewal || wallet;
            if (!command.prompt.empty()) {
                StackPanel form;
                form.Spacing(12);
                TextBlock instructions;
                instructions.Text(winrt::to_hstring(command.prompt));
                instructions.TextWrapping(TextWrapping::Wrap);
                form.Children().Append(instructions);
                if (preparing) {
                    if (needs & 2) {
                        input.Header(box_value(hstring(L"邮箱地址")));
                        input.MaxLength(254);
                        form.Children().Append(input);
                    }
                    code.Header(box_value(hstring(needs & 1 ? L"邀请码" : L"邀请码（可选）")));
                    code.MaxLength(43);
                    form.Children().Append(code);
                    if (needs & 4) {
                        password.Header(box_value(hstring(L"12 位 Telegram 绑定码")));
                        password.MaxLength(32);
                        form.Children().Append(password);
                    }
                    dialog.PrimaryButtonText((needs&2) && command.action=="access.prepare" ? L"发送验证码" : L"下一步");
                } else if (changing) {
                    password.Header(box_value(hstring(emailCode ? L"6 位邮箱验证码" : reset ? L"43 位一次性恢复码" : L"当前密码")));
                    password.MaxLength(emailCode ? 6 : reset ? 96 : 2048);
                    code.MaxLength(2048);
                    confirmation.MaxLength(2048);
                    code.Header(box_value(hstring(L"新密码")));
                    confirmation.Header(box_value(hstring(L"确认新密码")));
                    if (!registering || emailCode) form.Children().Append(password);
                    form.Children().Append(code);
                    form.Children().Append(confirmation);
                    dialog.PrimaryButtonText(registering ? L"创建账号" : reset ? L"确认重置密码" : L"保存新密码");
                    if (reset || registering) dialog.DefaultButton(ContentDialogButton::Close);
                } else if (binding || verifying) {
                    if (binding) {
                        password.Header(box_value(hstring(L"当前站点密码")));
                        password.MaxLength(1024);
                        form.Children().Append(password);
                        dialog.PrimaryButtonText(L"确认绑定");
                    }
                    if (renewal) dialog.PrimaryButtonText(L"预览期限");
                    if (wallet) dialog.PrimaryButtonText(L"查询积分");
                    code.Header(box_value(hstring(wallet ? L"当前站点密码" : renewal ? L"续期码" : (binding ? L"12 位绑定码" : L"6 位邮箱验证码"))));
                    code.MaxLength(wallet ? 1024 : renewal ? 64 : (binding ? 32 : 6));
                    form.Children().Append(code);
                } else {
                    if (command.action=="feedback.send" || command.action.starts_with("marks.") || command.action=="notebook.edit") {
                        input.AcceptsReturn(true);
                        input.TextWrapping(TextWrapping::Wrap);
                        input.Height(140);
                        if (command.action=="feedback.send") {
                            input.MaxLength(command.key=="request:" ? 1200 : 2000);
                            dialog.PrimaryButtonText(L"提交至站点");
                        }
                    }
                    input.Text(winrt::to_hstring(command.value));
                    form.Children().Append(input);
                    const bool name=command.action=="list.create" || command.action=="list.rename";
                    const bool automatic=command.action=="marks.add" || command.action=="marks.edit";
                    if (name || automatic || command.action=="notebook.edit") {
                        dialog.PrimaryButtonText(command.action=="list.create" ? winrt::to_hstring(command.label) : hstring(L"保存"));
                        input.PlaceholderText(name ? L"书单名称":L"书签备注");
                        Automation::AutomationProperties::SetName(input,input.PlaceholderText());
                        TextBlock count;
                        count.HorizontalAlignment(HorizontalAlignment::Right);
                        count.FontSize(12);
                        auto validate=[count,name,automatic,host=winrt::make_weak(dialog)](TextBox const& field) {
                            auto view=host.get();
                            if (!view) return;
                            auto raw=winrt::to_string(field.Text());
                            int n=raw.find('\0')==std::string::npos ? aud_reading_length(raw.c_str(),name ? 1u:0u):-1;
                            const int limit=name ? 100:2048;
                            view.IsPrimaryButtonEnabled(n>=0 && n<=limit && (n>0 || automatic));
                            std::wstring info;
                            if (n<0) info=L"请移除无效字符";
                            else if (n>limit) info=L"超出 "+std::to_wstring(n-limit)+L" 个字符";
                            else if (!n) info=automatic ? L"留空使用章节名和时间":name ? L"请输入书单名称":L"请输入备注";
                            if (n>=0) info+=L"    "+std::to_wstring(n)+L" / "+std::to_wstring(limit);
                            count.Style(desk::style(n<0 || n>limit ? L"TransferWarning":L"Note"));
                            count.Text(info);
                        };
                        validate(input);
                        input.TextChanged([validate](auto const& sender,auto&&) {validate(sender.template as<TextBox>());});
                        form.Children().Append(count);
                    }
                }
                dialog.Content(form);
            } else {
                dialog.Content(box_value(winrt::to_hstring(command.confirm)));
                dialog.DefaultButton(ContentDialogButton::Close);
            }
            prompting_=true;
            auto accepted = co_await dialog.ShowAsync()==ContentDialogResult::Primary;
            prompting_=false;
            if (preparing) {
                if (accepted) {
                    using namespace Windows::Data::Json;
                    JsonObject fields;
                    fields.SetNamedValue(L"email",JsonValue::CreateStringValue(input.Text()));
                    fields.SetNamedValue(L"invite",JsonValue::CreateStringValue(code.Password()));
                    fields.SetNamedValue(L"telegram",JsonValue::CreateStringValue(password.Password()));
                    command.key=winrt::to_string(fields.Stringify());
                }
                input.Text(L"");
                password.Password(L"");
                code.Password(L"");
            } else if (changing) {
                bool mismatch = accepted && code.Password()!=confirmation.Password();
                if (accepted && !mismatch) {
                    command.key=winrt::to_string(password.Password());
                    command.value=winrt::to_string(code.Password());
                }
                password.Password(L"");
                code.Password(L"");
                confirmation.Password(L"");
                if (mismatch) {
                    LibraryNote().Text(L"两次输入的新密码不一致，请重新填写");
                    co_return;
                }
            } else if (binding || verifying) {
                if (accepted) {
                    if (binding) command.key=winrt::to_string(code.Password());
                    command.value=winrt::to_string(binding ? password.Password() : code.Password());
                }
                password.Password(L"");
                code.Password(L"");
            } else if (accepted && !command.prompt.empty()) command.value=winrt::to_string(input.Text());
            if (!accepted) co_return;
        }
        if (LibraryOverlay().Visibility() == Visibility::Visible)
            requestPanel(command.action, std::move(command.key), std::move(command.value), command.arg);
    } catch (hresult_error const&) { prompting_=false; LibraryNote().Text(L"操作失败，请重试"); }
}
}
