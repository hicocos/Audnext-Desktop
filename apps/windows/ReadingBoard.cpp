#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <winrt/Windows.UI.Text.h>
#include <winrt/Microsoft.UI.Input.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
void col(Grid const& grid,double width=-1) {
    ColumnDefinition def;
    if (width>=0) def.Width({width,width==0 ? GridUnitType::Auto:GridUnitType::Pixel});
    grid.ColumnDefinitions().Append(def);
}
void put(Grid const& grid,FrameworkElement const& element,int n) {
    Grid::SetColumn(element,n);
    grid.Children().Append(element);
}
StackPanel bar(double gap=6) {
    StackPanel row;
    row.Orientation(Orientation::Horizontal);
    row.VerticalAlignment(VerticalAlignment::Center);
    row.Spacing(gap);
    return row;
}
TextBlock field(std::string const& value,double size,bool strong=false) {
    TextBlock text;
    if (!strong) text.Style(desk::style(L"Note"));
    if (strong) text.FontWeight({600});
    text.Text(winrt::to_hstring(value));
    text.TextTrimming(TextTrimming::CharacterEllipsis);
    text.FontSize(size);
    text.VerticalAlignment(VerticalAlignment::Center);
    if (!value.empty()) ToolTipService::SetToolTip(text,box_value(text.Text()));
    return text;
}
std::vector<AudTextMatch> hits(hstring const& value,hstring const& query) {
    std::vector<AudTextMatch> result;
    if (query.empty()) return result;
    uint32_t offset{};
    while (offset<value.size() && result.size()<32) {
        int length{};
        int at=::FindNLSStringEx(LOCALE_NAME_INVARIANT,FIND_FROMSTART|NORM_IGNORECASE,
             value.c_str()+offset,static_cast<int>(value.size()-offset),
             query.c_str(),static_cast<int>(query.size()),&length,nullptr,nullptr,0);
        if (at<0 || length<=0) break;
        offset+=static_cast<uint32_t>(at);
        result.push_back({offset,static_cast<uint32_t>(length)});
        offset+=static_cast<uint32_t>(length);
    }
    return result;
}
}

void MainWindow::buildReading(PanelData const& data) {
    auto const& s=*data.reading;
    const bool notes=s.kind=="notebook" || s.kind=="compare" || s.kind=="marks" || s.kind=="select" || s.kind=="books";
    auto picks=bar(),tools=bar();
    std::vector<PanelCommand> tabs,more,pages;
    for (auto const& c:data.actions) {
        if (c.tone=="main") picks.Children().Append(transferAction(c));
        else if (c.tone=="search") boardSearch(c,s.placeholder);
        else if (c.tone=="tab" || c.tone=="activeTab") tabs.push_back(c);
        else if (c.tone=="utility") tools.Children().Append(transferAction(c));
        else if (c.icon.starts_with("chevron-")) pages.push_back(c);
        else if (c.tone!="side" && c.tone!="legacy") more.push_back(c);
    }
    for (auto const& c:data.actions) if (c.tone=="side") picks.Children().Append(transferAction(c));
    if (!more.empty()) picks.Children().Append(transferMenu(more,false,L"更多操作"));

    Border header;
    header.Style(desk::style(usesGlass() ? L"GlassCard":L"PanelCard"));
    header.Padding({14,7,15,7});
    settingCards_.push_back(header);
    Grid box;
    box.ColumnSpacing(12);
    col(box,80); col(box); col(box,0);
    Image seal;
    seal.Width(80); seal.Height(64);
    put(box,seal,0);
    setSeal(transferSeal_,seal,0,-1,notes ? 1:0);
    StackPanel group;
    group.VerticalAlignment(VerticalAlignment::Center);
    group.Spacing(5);
    group.Children().Append(field(s.headline,18,true));
    group.Children().Append(field(s.caption,13));
    put(box,group,1);
    put(box,picks,2);
    header.Child(box);
    LibraryRows().Children().Append(header);
    if (!tabs.empty()) boardTabs(tabs,tools);
    else if (tools.Children().Size()) {
        Grid line;
        col(line); col(line,0);
        put(line,field(s.location,13),0);
        put(line,tools,1);
        LibraryRows().Children().Append(line);
    }
    if (data.rows.empty()) {
        Border card;
        card.Style(desk::style(usesGlass() ? L"GlassCard":L"PanelCard"));
        card.Padding({16,28,16,28});
        settingCards_.push_back(card);
        StackPanel text;
        text.Spacing(10);
        text.HorizontalAlignment(HorizontalAlignment::Center);
        auto title=field(s.empty,17,true);
        title.HorizontalAlignment(HorizontalAlignment::Center);
        text.Children().Append(title);
        text.Children().Append(field(s.guidance,13));
        for (auto const& c:more) {
            if (c.action=="list.reset" || c.action=="notebook.reset" || c.action=="marks.filter") {
                auto reset=transferAction(c);
                reset.HorizontalAlignment(HorizontalAlignment::Center);
                text.Children().Append(reset);
            }
        }
        card.Child(text);
        LibraryRows().Children().Append(card);
    }
    for (auto const& row:data.rows) addReadingCard(row,s);
    if (!pages.empty()) {
        Grid line;
        col(line); col(line,0);
        auto buttons=bar();
        for (auto const& page:pages) buttons.Children().Append(transferAction(page));
        put(line,field(s.location,13),0);
        put(line,buttons,1);
        LibraryRows().Children().Append(line);
    }
    // Use the existing low-priority, interruptible cover queue. Tokens are
    // unique to this reading panel, even if several books have the same title.
    if (!boardImages_.empty()) {
        {
            std::lock_guard lock{mutex_};
            for (auto const& target:boardImages_) {
                if (std::any_of(coversPending_.begin(),coversPending_.end(),[&](auto const& r) {
                    return r.item==target.first;
                })) continue;
                Request job;
                job.action=Action::Thumbnail;
                job.serial=serial_;
                job.item=target.first;
                job.operation="paper";
                job.section=AUD_CATALOG;
                coversPending_.push_back(std::move(job));
            }
        }
        changed_.notify_one();
    }
}

void MainWindow::addReadingCard(PanelEntry const& row,ReadingSummary const& s) {
    bool fragment=s.kind=="notebook" || s.kind=="compare" || s.kind=="marks" || s.kind=="select";
    auto query=winrt::to_hstring(s.query);
    auto label=[&](std::string const& text,double size,bool heading=false) {
        auto result=field(text,size,heading);
        markMatch(result,hits(result.Text(),query));
        return result;
    };
    Border card;
    card.Style(desk::style(row.flags==1 ? L"PanelHighlight":usesGlass() ? L"GlassCard":L"PanelCard"));
    if (row.flags!=1) settingCards_.push_back(card);
    double inset=s.kind=="pick" ? 8.:11.;
    card.Padding({15,inset,15,inset});
    Grid content;
    content.ColumnSpacing(12);
    int column{};
    if (!fragment && !row.number.empty()) {
        col(content,0);
        auto number=field(row.number,13,true);
        number.FontFamily(NowTime().FontFamily());
        number.Style(desk::style(L"TransferAccent"));
        auto move=std::find_if(row.actions.begin(),row.actions.end(),[](auto const& c){
            return c.tone=="move" && c.action=="list.move";
        });
        if (move==row.actions.end()) put(content,number,column++);
        else {
            Border grip;
            grip.MinWidth(30);
            grip.Height(51);
            grip.VerticalAlignment(VerticalAlignment::Center);
            grip.Background(desk::color(0,0));
            StackPanel labelStack;
            labelStack.VerticalAlignment(VerticalAlignment::Center);
            labelStack.Spacing(4);
            number.HorizontalAlignment(HorizontalAlignment::Center);
            labelStack.Children().Append(number);
            for (int y=0;y<2;++y) {
                auto dots=bar(3);
                dots.HorizontalAlignment(HorizontalAlignment::Center);
                for (int x=0;x<3;++x) {
                    Border dot;
                    dot.Width(3); dot.Height(3);
                    dot.Background(number.Foreground());
                    dot.CornerRadius({1.5,1.5,1.5,1.5});
                    dots.Children().Append(dot);
                }
                labelStack.Children().Append(dots);
            }
            grip.Child(labelStack);
            put(content,grip,column++);
            setupListHandle(row,*move,card,grip);
        }
    }
    if (s.kind!="pick") {
        col(content,48);
        Border jacket;
        jacket.VerticalAlignment(VerticalAlignment::Center);
        jacket.Height(60);
        jacket.CornerRadius({7,7,7,7});
        if (auto print=jacketPrint(row.key)) jacket.Background(print);
        else jacket.Child(desk::icon(fragment ? L"bookmark":L"playlist",24));
        if (!row.cover.empty() || row.paperCover.starts_with("reading/")) {
            Image image;
            image.Stretch(Media::Stretch::UniformToFill);
            jacket.Child(image);
            if (!row.cover.empty()) showImage(image,row.cover);
            else boardImages_.emplace_back(row.paperCover,image);
        }
        put(content,jacket,column++);
    }
    col(content);
    StackPanel body;
    body.VerticalAlignment(VerticalAlignment::Center);
    body.Spacing(5);
    Grid heading;
    col(heading);
    put(heading,label(row.title,readingSize(15),true),0);
    if (!row.statusLabel.empty()) {
        heading.ColumnSpacing(9);
        col(heading,0);
        auto badge=field(row.statusLabel,12,true);
        badge.Style(desk::style(row.warning ? L"TransferWarning" : L"TransferAccent"));
        put(heading,badge,1);
    }
    body.Children().Append(heading);

    auto actions=bar(5);
    bool timed=false;
    for (auto tone:{"primary","side","quick"}) {
        for (auto c:row.actions) {
            if (c.tone!=tone) continue;
            auto name=c.label+" · "+row.title;
            if (c.action=="notebook.play" || c.action=="exact") {
                c.label=row.number;
                name+=" · "+row.number;
                timed=true;
            }
            auto button=transferAction(c);
            desk::tip(button,winrt::to_hstring(name));
            if (!firstBoardAction_) firstBoardAction_=button;
            actions.Children().Append(button);
        }
    }
    std::vector<PanelCommand> more;
    for (auto const& c:row.actions)
        if (c.tone!="primary" && c.tone!="quick" && c.tone!="side") more.push_back(c);
    if (!more.empty()) {
        auto button=transferMenu(more,false,hstring(L"管理「")+winrt::to_hstring(row.title)+L"」");
        actions.Children().Append(button);
        if (!firstBoardAction_) firstBoardAction_=button;
    }
    if (fragment && !row.detail.empty()) {
        auto text=label(row.detail,readingSize(14));
        text.TextWrapping(TextWrapping::Wrap);
        text.MaxLines(3);
        body.Children().Append(text);
        Button expand;
        expand.Style(desk::style(L"Quiet"));
        expand.Padding({4,1,4,1});
        expand.MinHeight(21);
        expand.FontSize(12);
        expand.Content(box_value(L"展开全文"));
        expand.Visibility(Visibility::Collapsed);
        auto target=winrt::make_weak(expand);
        text.IsTextTrimmedChanged([target](auto const& sender,auto&&) {
            if (auto key=target.get()) {
                auto line=sender.template as<TextBlock>();
                key.Visibility(line.MaxLines()==0 || line.IsTextTrimmed() ? Visibility::Visible:Visibility::Collapsed);
            }
        });
        expand.Click([text](auto const& sender,auto&&) {
            bool open=text.MaxLines()!=0;
            text.MaxLines(open ? 0:3);
            sender.template as<Button>().Content(box_value(hstring(open ? L"收起":L"展开全文")));
        });
        body.Children().Append(expand);
    }
    auto meta=row.info;
    if (s.kind=="notebook" && timed && meta.starts_with(row.number+"  ·  "))
        meta.erase(0,row.number.size()+std::string("  ·  ").size());
    if (s.kind=="marks" && !timed) meta=row.number+"  ·  "+meta;
    body.Children().Append(label(meta,readingSize(12)));
    if (!fragment && !row.detail.empty()) body.Children().Append(label(row.detail,readingSize(13)));
    if (s.kind=="marks" && row.fraction>=0) {
        ProgressBar meter;
        meter.Height(3);
        meter.Maximum(10000);
        meter.Value(row.fraction);
        Automation::AutomationProperties::SetName(meter,L"书签在专辑中的位置");
        body.Children().Append(meter);
    }
    put(content,body,column++);
    if (actions.Children().Size()) {
        col(content,0);
        put(content,actions,column);
    }
    card.Child(content);
    LibraryRows().Children().Append(card);
}

// Reorder inside this window only. No data package or OS drag session is
// created. The sequence number is meaningful only with this list revision.
void MainWindow::setupListHandle(PanelEntry const& row,PanelCommand const& move,Border const& card,Border const& grip) {
    auto index=listHandles_.size();
    listHandles_.push_back({card,grip,move,row.number});
    grip.CornerRadius({10,10,10,10});
    desk::tip(grip,L"拖动调整顺序，或点击指定目标位置");
    auto weak=get_weak();
    auto token=transferGeneration_;
    grip.PointerPressed([weak,token,index](auto const& sender,auto const& args) {
        auto self=weak.get();
        if (!self || self->busy_ || token!=self->transferGeneration_ || self->movingBook_) return;
        auto host=sender.template as<Border>();
        auto point=args.GetCurrentPoint(host);
        if (!point.Properties().IsLeftButtonPressed() || !host.CapturePointer(args.Pointer())) return;
        self->movingBook_=index;
        self->listPointer_=point.PointerId();
        self->previewListMove(args.GetCurrentPoint(self->LibraryScroll()).Position(),false);
        args.Handled(true);
    });
    grip.PointerMoved([weak,token,index](auto&&,auto const& args) {
        if (auto self=weak.get(); self && token==self->transferGeneration_ && self->movingBook_==index &&
            args.Pointer().PointerId()==self->listPointer_) {
            self->previewListMove(args.GetCurrentPoint(self->LibraryScroll()).Position(),true);
            args.Handled(true);
        }
    });
    grip.PointerReleased([weak,token,index](auto const& sender,auto const& args) {
        auto self=weak.get();
        if (!self || token!=self->transferGeneration_ || self->movingBook_!=index ||
            args.Pointer().PointerId()!=self->listPointer_) return;
        auto host=sender.template as<Border>();
        auto point=args.GetCurrentPoint(host).Position();
        self->previewListMove(args.GetCurrentPoint(self->LibraryScroll()).Position(),false);
        auto target=self->targetBook_;
        auto command=self->listHandles_[index].command;
        self->cancelListMove();
        host.ReleasePointerCapture(args.Pointer());
        args.Handled(true);
        if (!target || self->busy_ || token!=self->transferGeneration_) return;
        if (*target==index) {
            if (point.X>=0 && point.X<host.ActualWidth() && point.Y>=0 && point.Y<host.ActualHeight())
                self->performPanel(command);
            return;
        }
        auto const& to=self->listHandles_[*target];
        if (to.command.arg!=command.arg) self->requestPanel(command.action,command.key,to.number,command.arg);
    });
    auto cancel=[weak,token,index](auto&&,auto&&) {
        if (auto self=weak.get(); self && token==self->transferGeneration_ && self->movingBook_==index)
            self->cancelListMove();
    };
    grip.PointerCanceled(cancel);
    grip.PointerCaptureLost(cancel);
}

void MainWindow::previewListMove(Windows::Foundation::Point point,bool scroll) {
    auto host=LibraryScroll();
    targetBook_.reset();
    if (point.X>=0 && point.X<host.ActualWidth() && point.Y>=0 && point.Y<host.ActualHeight()) {
        if (scroll && (point.Y<23 || point.Y>host.ActualHeight()-23))
            host.ScrollToVerticalOffset(std::clamp(host.VerticalOffset()+(point.Y<23 ? -14.:14.),0.,host.ScrollableHeight()));
        for (size_t i=0;i<listHandles_.size();++i) {
            auto card=listHandles_[i].card;
            if (!card.IsLoaded()) continue;
            auto p=host.TransformToVisual(card).TransformPoint(point);
            if (p.Y>=0 && p.Y<card.ActualHeight() && p.X>=0 && p.X<card.ActualWidth()) {
                targetBook_=i;
                break;
            }
        }
    }
    for (auto const& handle:listHandles_) {
        auto group=handle.command.arg;
        bool source=movingBook_ && listHandles_[*movingBook_].command.arg==group;
        bool target=!source && targetBook_ && listHandles_[*targetBook_].command.arg==group;
        handle.card.Opacity(source ? 0.64:1.);
        handle.grip.Background(target ? desk::color(0x20BE9D,88):desk::color(0,0));
        handle.card.Style(desk::style(target ? L"PanelHighlight":usesGlass() ? L"GlassCard":L"PanelCard"));
    }
}
void MainWindow::cancelListMove() {
    if (!movingBook_) return;
    movingBook_.reset();
    previewListMove({-1.f,-1.f},false);
}
}
