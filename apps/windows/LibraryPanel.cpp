#include "pch.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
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
    int matches=0;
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
    for (auto& group:toolGroups_) {
        const bool visible=matchesText(group.words);
        const bool chosen=visible && !all && group.id==selectedGroup_;
        const bool direct=searching && std::any_of(group.commands.begin(),group.commands.end(),
            [&](auto const& entry) {return matchesText(entry.first);});
        group.first=nullptr;
        for (auto const& [words,button] : group.commands) {
            const bool show=!direct || matchesText(words);
            button.Visibility(show ? Visibility::Visible : Visibility::Collapsed);
            if (!group.first && show) group.first=button;
        }
        group.tab.Visibility(visible ? Visibility::Visible : Visibility::Collapsed);
        group.tab.Style(desk::style(chosen ? L"NavSelected" : L"NavAction"));
        group.card.Visibility(visible && (chosen || all) ? Visibility::Visible : Visibility::Collapsed);
        if (visible) ++matches;
    }
    LibraryNote().Visibility(searching ? Visibility::Visible : Visibility::Collapsed);
    LibraryNote().Text(!matches ? hstring(L"未找到匹配的功能，试试“下载”“字幕”或“同步”。") :
        hstring(L"找到 "+std::to_wstring(matches)+L" 个分类，按 Enter 或 ↓ 移到第一个功能"));
    if (scroll) LibraryScroll().ScrollToVerticalOffset(0);
}

void MainWindow::appendCategory(PanelEntry const& row) {
    static constexpr const wchar_t* icons[] = {L"volume",L"bookmark",L"download",L"history",L"user-round",L"sun",L"book-open"};
    const bool standard=row.flags>=61 && row.flags<=67;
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
    desk::tip(tab,title.Text());
    tab.Click([weak=get_weak(),id=row.title](auto&&,auto&&) {
        if (auto self=weak.get(); self && !self->busy_) {
            self->selectedGroup_=id;
            self->filterTools(true,true);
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
    for (auto const& value : {row.info,row.detail}) {
        if (value.empty()) continue;
        TextBlock detail;
        detail.Style(desk::style(L"Note"));
        detail.TextWrapping(TextWrapping::Wrap);
        detail.Text(winrt::to_hstring(value));
        body.Children().Append(detail);
    }
    std::string words=row.title+" "+(standard?row.key:"")+" "+row.info+" "+row.detail;
    ToolGroup group{std::string{},card,nullptr,tab,row.title,{}};
    for (auto const& cmd:row.actions) {
        words+=" "+cmd.label+" "+cmd.hint;
        Button button;
        button.Style(desk::style(L"PanelMenu"));
        Grid line;
        ColumnDefinition a,b,c;
        a.Width({36,GridUnitType::Pixel});
        c.Width({20,GridUnitType::Pixel});
        line.ColumnDefinitions().Append(a);
        line.ColumnDefinitions().Append(b);
        line.ColumnDefinitions().Append(c);
        line.ColumnSpacing(13);
        Border plate;
        plate.Background(desk::color(0x23C8AB,33));
        plate.CornerRadius({10,10,10,10});
        plate.Height(36);
        auto glyph=desk::icon(cmd.icon.empty() ? hstring(L"settings") : winrt::to_hstring(cmd.icon));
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
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(button,caption.Text());
        button.Click([weak=get_weak(),cmd](auto&&,auto&&){
            if (auto self=weak.get(); self && !self->busy_) self->performPanel(cmd);
        });
        body.Children().Append(button);
        group.commands.emplace_back(normalized(cmd.label+" "+cmd.hint),button);
    }
    card.Child(body);
    group.words=normalized(std::move(words));
    toolGroups_.push_back(std::move(group));
    LibraryRows().Children().Append(card);
}

void MainWindow::setupLibrary() {
    ToolFilter().TextChanged([this](auto&&,auto&&){ filterTools(true); });
    ToolFilter().KeyDown([this](auto&&,auto&& args) {
        using Key=Windows::System::VirtualKey;
        if (busy_ || (args.Key()!=Key::Enter && args.Key()!=Key::Down)) return;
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
        } else if (!busy_) closeLibrary();
    });
    LibraryOverlay().KeyDown([this](auto&&, auto&& args) {
        if (args.Key() == Windows::System::VirtualKey::Escape && (!busy_ || batchActive_)) {
            args.Handled(true);
            if (ToolFilter().Visibility()==Visibility::Visible && !ToolFilter().Text().empty()) {
                ToolFilter().Text(L"");
                ToolFilter().Focus(FocusState::Keyboard);
                return;
            }
            if (batchActive_) {
                stopBatch_=true;
                LibraryClose().Content(box_value(hstring(L"正在停止…")));
            } else closeLibrary();
        }
    });
}
void MainWindow::closeLibrary() {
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
    selectedGroup_.clear();
    Categories().Children().Clear();
    CategoryRail().Visibility(Visibility::Collapsed);
    LibraryNote().Visibility(Visibility::Visible);
    ToolFilter().Visibility(Visibility::Collapsed);
    ToolFilter().Text(L"");
    LibraryOverlay().Visibility(Visibility::Collapsed);
    LibraryBack().Visibility(Visibility::Collapsed);
    LibraryRows().Children().Clear();
    LibraryTitle().Text(L"");
    LibraryNote().Text(L"");
    LibraryWait().IsActive(false);
    Workspace().IsHitTestVisible(true);
    TransportBar().IsHitTestVisible(true);
    badgeDelay_ = 0;
    if (downloadsEdited_ && !busy_ && currentSection()==AUD_DOWNLOADS &&
        BrowserView().Visibility()==Visibility::Visible) request(index_);
    if (recordsEdited_ && !busy_ && (currentSection()==AUD_LISTENING || currentSection()==AUD_HOME) &&
        BrowserView().Visibility()==Visibility::Visible) request(0,false,true);
    downloadsEdited_=false;
    recordsEdited_=false;
}
void MainWindow::updateBadge(PanelData const& data) {
    ReadingLabel().Text(data.next.empty() ? L"我的收听" : L"我的收听 · 更新");
    announcementFirst_ = data.value == 0 && data.flags != 0;
    InboxBadge().Text(data.value ? winrt::to_hstring(data.title) : hstring(L"消息"));
    NoticeDot().Visibility(announcementFirst_ ? Visibility::Visible : Visibility::Collapsed);
    InboxBadge().Tag(box_value(true));
}
void MainWindow::renderLibrary(PanelData const& data) {
    Workspace().IsHitTestVisible(false);
    TransportBar().IsHitTestVisible(false);
    LibraryOverlay().Visibility(Visibility::Visible);
    LibraryBack().Visibility(data.previous.empty() ? Visibility::Collapsed : Visibility::Visible);
    if (!data.previous.empty()) {
        auto target = hstring(L"返回") + winrt::to_hstring(data.previous);
        ToolTipService::SetToolTip(LibraryBack(),box_value(target + L"  (Alt+←)"));
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(LibraryBack(),target);
    }
    toolGroups_.clear();
    const bool tools=data.flags==61;
    Categories().Children().Clear();
    CategoryRail().Visibility(tools ? Visibility::Visible : Visibility::Collapsed);
    LibraryNote().Visibility(Visibility::Visible);
    ToolFilter().Visibility(tools ? Visibility::Visible : Visibility::Collapsed);
    ToolFilter().Width(Root().ActualWidth()<660 ? 165 : 248);
    LibraryTitle().Text(winrt::to_hstring(data.title));
    LibraryNote().Text(winrt::to_hstring(data.note));
    LibraryRows().Children().Clear();
    auto appendActions = [this](StackPanel const& target, auto const& commands, double available = 535.0, bool card = false) {
        const double width=Root().ActualWidth();
        available=(std::max)(160.0,(std::min)(available+65.0,width>0 ? width-165.0 : 570.0));
        Button first{nullptr};
        StackPanel line{nullptr};
        double used = 0;
        for (auto const& cmd : commands) {
            Button b;
            if (!first) first=b;
            auto style = cmd.tone=="remove" ? L"PanelRemove" : cmd.tone=="selected" ? L"PanelSelected" :
                cmd.tone=="primary" ? L"CallToAction" : card ? L"PanelChoice" : L"SoftAction";
            b.Style(desk::style(style));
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
            if (!cmd.confirm.empty()) desk::tip(b,winrt::to_hstring(cmd.confirm));
            else if (title.size()>16) desk::tip(b,title);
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
    if (!data.picture.empty()) {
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
    } else appendActions(LibraryRows(), data.actions);
    bool plotted = false;
    for (auto const& row : data.rows) {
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
        card.Style(desk::style(row.flags==1 ? L"PanelHighlight" : L"PanelCard"));
        StackPanel content;
        content.Spacing(8);
        auto text = [&](std::string const& value, double size, double opacity) {
            if (value.empty()) return;
            TextBlock field;
            field.Text(winrt::to_hstring(value));
            field.TextWrapping(TextWrapping::Wrap);
            field.IsTextSelectionEnabled(true);
            field.FontSize(readingSize(size));
            if (size>=16) field.FontWeight({600});
            field.Opacity(opacity);
            content.Children().Append(field);
        };
        text(row.title,16,1);
        text(row.info,13,0.77);
        text(row.detail,14,1);
        appendActions(content,row.actions,535.0,true);
        card.Child(content);
        LibraryRows().Children().Append(card);
    }
    if (tools) filterTools(false);
    LibraryScroll().UpdateLayout();
    LibraryScroll().ScrollToVerticalOffset(static_cast<double>(data.offset));
    if (tools) ToolFilter().Focus(FocusState::Programmatic);
    else LibraryClose().Focus(FocusState::Programmatic);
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
                }
                dialog.Content(form);
            } else {
                dialog.Content(box_value(winrt::to_hstring(command.confirm)));
                dialog.DefaultButton(ContentDialogButton::Close);
            }
            auto accepted = co_await dialog.ShowAsync()==ContentDialogResult::Primary;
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
    } catch (hresult_error const&) { LibraryNote().Text(L"操作失败，请重试"); }
}
}
