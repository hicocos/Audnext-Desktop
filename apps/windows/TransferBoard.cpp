#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <winrt/Microsoft.UI.Xaml.Automation.Peers.h>
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>
#include <winrt/Windows.UI.Text.h>
#include <cstring>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;

namespace {
void column(Grid const& grid, double pixels=-1) {
    ColumnDefinition col;
    if (pixels>=0) col.Width({pixels,pixels==0 ? GridUnitType::Auto:GridUnitType::Pixel});
    grid.ColumnDefinitions().Append(col);
}
void place(Grid const& grid,FrameworkElement const& child,int index) {
    Grid::SetColumn(child,index);
    grid.Children().Append(child);
}
TextBlock caption(std::string const& text, double size, bool bold=false) {
    TextBlock out;
    if (!bold) out.Style(desk::style(L"Note"));
    out.FontSize(size);
    if (bold) out.FontWeight({600});
    out.Text(winrt::to_hstring(text));
    out.TextTrimming(TextTrimming::CharacterEllipsis);
    out.VerticalAlignment(VerticalAlignment::Center);
    if (!text.empty()) ToolTipService::SetToolTip(out,box_value(out.Text()));
    return out;
}
void setMeter(ProgressBar const& bar,int state,int fraction,int listened) {
    const int value=state==4 ? listened:fraction;
    bar.Visibility(state>=1 && state<=4 && value>=0 ? Visibility::Visible:Visibility::Collapsed);
    bar.Value(std::max(0,value));
}
}

// The resting seal holds only one premultiplied bitmap. Its dispatcher timer
// runs while the surface lifts or settles and never drives progress polling.
struct TransferSeal {
    Image image{nullptr};
    Media::Imaging::WriteableBitmap pixels{nullptr};
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
    motion::Clock::time_point tick{};
    motion::Spring lift;
    bool inside{},night{};
    int state{-1},progress{-1},phase{-1},stationery{-1};
    ~TransferSeal() { if (timer) timer.Stop(); }

    void draw(bool animate, bool force=false) {
        bool moving=lift.step(animate && inside ? 1.:0.,motion::elapsed(tick),animate,AUD_SPRING_NAV);
        if (moving) {
            if (!timer.IsRunning()) timer.Start();
        } else {
            timer.Stop();
            tick={};
        }
        auto value=static_cast<int>(std::round(lift.value*60));
        auto dark=image.ActualTheme()==ElementTheme::Dark;
        if (!force && night==dark && phase==value) return;
        phase=value;
        night=dark;
        std::unique_ptr<AudImage,decltype(&aud_image_free)> art{
            stationery<0 ? aud_glass_transfer(state,progress,static_cast<float>(phase)/60.f,night ? 1u:0u) :
                aud_glass_stationery(static_cast<uint32_t>(stationery),static_cast<float>(phase)/60.f,night ? 1u:0u),aud_image_free};
        if (!art || aud_image_size(art.get())!=240*192*4) return;
        if (!pixels) {
            pixels=Media::Imaging::WriteableBitmap(240,192);
            image.Source(pixels);
        }
        std::memcpy(pixels.PixelBuffer().data(),aud_image_bytes(art.get()),aud_image_size(art.get()));
        pixels.Invalidate();
    }
};

void MainWindow::setSeal(std::shared_ptr<TransferSeal>& ref,Image const& image,int state,int progress,int stationery) {
    if (!ref || ref->image!=image) {
        ref=std::make_shared<TransferSeal>();
        ref->image=image;
        ref->timer=Root().DispatcherQueue().CreateTimer();
        ref->timer.Interval(16ms);
        std::weak_ptr<TransferSeal> link=ref;
        auto step=[weak=get_weak(),link](bool force) {
            auto self=weak.get();
            if (auto item=link.lock(); item && self)
                item->draw(self->glassMoves() && self->usesGlass() && item->image.IsLoaded(),force);
        };
        ref->timer.Tick([step](auto&&,auto&&) { step(false); });
        image.PointerEntered([link,step](auto&&,auto&&) { if (auto item=link.lock()) {item->inside=true;step(false);} });
        image.PointerExited([link,step](auto&&,auto&&) { if (auto item=link.lock()) {item->inside=false;step(false);} });
        image.Unloaded([link](auto&&,auto&&) { if (auto item=link.lock()) {item->inside=false;item->draw(false);} });
        image.ActualThemeChanged([step](auto&&,auto&&) {step(false);});
        Automation::AutomationProperties::SetAccessibilityView(image,Automation::Peers::AccessibilityView::Raw);
    }
    bool changed=state!=ref->state || progress!=ref->progress || ref->stationery!=stationery;
    ref->stationery=stationery;
    ref->state=state;
    ref->progress=progress;
    ref->draw(usesGlass() && glassMoves(),changed);
}

void MainWindow::showTransferTotals(TransferSummary const& s) {
    if (transferTotals_.empty()) {
        Border top;
        top.Style(desk::style(usesGlass() ? L"GlassCard":L"PanelCard"));
        top.Padding({12,6,17,6});
        settingCards_.push_back(top);
        Grid content;
        content.ColumnSpacing(12);
        column(content,95); column(content); column(content,0);
        Image mark;
        mark.Width(95); mark.Height(76);
        place(content,mark,0);
        setSeal(transferSeal_,mark,0,-1);
        for (int i=0;i<2;++i) {
            StackPanel group;
            group.Spacing(6);
            group.VerticalAlignment(VerticalAlignment::Center);
            auto head=caption("",i ? 13:20,true);
            auto foot=caption("",12);
            if (i) {
                head.TextAlignment(TextAlignment::Right);
                foot.TextAlignment(TextAlignment::Right);
                head.Style(desk::style(L"TransferAccent"));
            }
            for (auto const& field:{head,foot}) {
                transferTotals_.push_back(field);
                group.Children().Append(field);
            }
            place(content,group,i+1);
        }
        top.Child(content);
        LibraryRows().Children().Append(top);
    }
    auto value=[&](size_t i,std::wstring const& text) {
        auto field=transferTotals_[i];
        if (field.Text()!=text) {
            field.Text(text);
            ToolTipService::SetToolTip(field,box_value(field.Text()));
        }
    };
    value(0,std::to_wstring(s.ready)+L" 本可离线收听");
    value(1,L"总时长 "+std::wstring(winrt::to_hstring(s.duration))+L"  ·  已保存 "+winrt::to_hstring(s.size).c_str());
    value(2,L"排队与下载 "+std::to_wstring(s.pending)+L"    暂停 "+std::to_wstring(s.paused)+L"    失败 "+std::to_wstring(s.failed));
    value(3,s.free.empty() ? L"本机共 "+std::to_wstring(s.count)+L" 本" : L"磁盘可用 "+std::wstring(winrt::to_hstring(s.free)));
}

void MainWindow::drawTransferSummary(PanelData const& data) {
    auto const& s=*data.transfers;
    showTransferTotals(s);
    int fraction=-1;
    for (auto const& row:data.rows) if (row.state==2) fraction=row.fraction;
    setSeal(transferSeal_,transferSeal_->image,s.pending ? 2:s.failed ? 5:s.paused ? 3:s.ready ? 4:0,fraction);
}

Button MainWindow::transferAction(PanelCommand const& cmd) {
    Button key;
    const bool tab=cmd.tone=="tab" || cmd.tone=="activeTab";
    key.Style(desk::style((cmd.tone=="primary" || cmd.tone=="main") ? L"CallToAction":cmd.tone=="activeTab" ? L"GlassActiveTool":
        tab ? L"Quiet":usesGlass() ? L"GlassChoice":L"SoftAction"));
    key.Padding({tab ? 7.:10.,4,tab ? 7.:10.,4});
    key.MinWidth(0);
    key.Height(32);
    key.CornerRadius({16,16,16,16});
    auto label=winrt::to_hstring(cmd.label);
    StackPanel content;
    content.Orientation(Orientation::Horizontal);
    content.Spacing(5);
    if (!cmd.icon.empty()) content.Children().Append(desk::icon(winrt::to_hstring(cmd.icon),15));
    auto title=caption(cmd.label,13,true);
    if (tab && cmd.badge) title.Text(label+L" "+(cmd.badge>99 ? hstring(L"99+"):winrt::to_hstring(cmd.badge)));
    if (cmd.tone=="quick") {
        key.Width(32); key.Padding({0,0,0,0});
    } else content.Children().Append(title);
    key.Content(content);
    if (tab) {
        label=label+L"，"+winrt::to_hstring(cmd.badge)+(boardScope_=="transfers" ? L" 本":L" 项");
        if (cmd.tone=="activeTab") Automation::AutomationProperties::SetItemStatus(key,L"已选中");
    }
    desk::tip(key,label);
    key.Click([weak=get_weak(),cmd,token=transferGeneration_](auto&&,auto&&) {
        if (auto self=weak.get(); self && token==self->transferGeneration_ && !self->busy_) self->performPanel(cmd);
    });
    return key;
}
Button MainWindow::transferMenu(std::vector<PanelCommand> const& commands,bool sort,hstring const& label) {
    MenuFlyout menu;
    Button key;
    key.Style(desk::style(usesGlass() ? L"GlassChoice":L"SoftAction"));
    key.MinWidth(0);
    key.Width(33);
    key.Height(32);
    key.CornerRadius({16,16,16,16});
    key.Padding({0,0,0,0});
    key.Content(desk::icon(sort ? L"arrow-up-down":L"more-horizontal",17));
    desk::tip(key,label);
    for (auto const& cmd:commands) {
        MenuFlyoutItem item;
        if (cmd.tone=="remove" && menu.Items().Size()) menu.Items().Append(MenuFlyoutSeparator{});
        const bool checked=cmd.tone=="activeSort";
        item.Text((checked ? hstring(L"✓  "):hstring{})+winrt::to_hstring(cmd.label));
        if (checked) {
            item.IsEnabled(false);
            desk::tip(key,hstring(L"排序 · ")+winrt::to_hstring(cmd.label));
            if (LibraryPlate().ActualWidth()>=650 || (LibraryPlate().ActualWidth()<1 && Root().ActualWidth()>720)) {
                StackPanel picker;
                picker.Orientation(Orientation::Horizontal);
                picker.Spacing(6);
                picker.Children().Append(desk::icon(L"arrow-up-down",15));
                picker.Children().Append(caption(cmd.label,13,true));
                key.Width(104);
                key.Content(picker);
            }
        }
        item.Click([weak=get_weak(),cmd,token=transferGeneration_](auto&&,auto&&) {
            if (auto self=weak.get(); self && self->transferGeneration_==token && !self->busy_)
                self->performPanel(cmd);
        });
        menu.Items().Append(item);
    }
    menu.Opened([weak=get_weak()](auto&&,auto&&) {if (auto self=weak.get()) self->transferMenuOpen_=true;});
    menu.Closed([weak=get_weak()](auto&&,auto&&) {if (auto self=weak.get()) self->transferMenuOpen_=false;});
    key.Flyout(menu);
    return key;
}

void MainWindow::setupTransferSearch() {
    transferDelay_=Root().DispatcherQueue().CreateTimer();
    transferDelay_.Interval(180ms);
    transferDelay_.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) self->findTransfers();
    });
    watchSearch(TransferQuery(),[this] {
        if (loadingQuery_ || !transferSearch_) return;
        transferDelay_.Stop();
        if (winrt::to_string(TransferQuery().Text())!=transferSearch_->value || busy_)
            transferDelay_.Start();
    });
    TransferQuery().KeyDown([this](auto&&,auto&& args) {
        using K=Windows::System::VirtualKey;
        if (composing_ || !transferSearch_) return;
        if (args.Key()==K::Enter) { args.Handled(true); findTransfers(); }
        else if (args.Key()==K::Down && !busy_ && (currentTransferTab_ || firstBoardAction_)) {
            args.Handled(true);
            (currentTransferTab_ ? currentTransferTab_:firstBoardAction_).Focus(FocusState::Keyboard);
        }
    });
}
void MainWindow::finishTransferSearch() {
    transferSearch_.reset();
    if (transferDelay_) transferDelay_.Stop();
    TransferSearchWell().Visibility(Visibility::Collapsed);
    if (!TransferQuery().Text().empty()) TransferQuery().Text(L"");
}
void MainWindow::findTransfers() {
    if (busy_ || composing_ || prompting_ || transferMenuOpen_) return;
    transferDelay_.Stop();
    if (!transferSearch_ || LibraryOverlay().Visibility()!=Visibility::Visible) return;
    auto query=winrt::to_string(TransferQuery().Text());
    auto const& cmd=*transferSearch_;
    if (query!=cmd.value) requestPanel(cmd.action,cmd.action=="transfers" ? "live":cmd.key,query,cmd.arg);
}

void MainWindow::boardSearch(PanelCommand const& cmd,std::string const& placeholder) {
    transferSearch_=cmd;
    transferDelay_.Interval(cmd.action=="list.catalog.search" ? 350ms:180ms);
    TransferSearchWell().Visibility(Visibility::Visible);
    TransferQuery().PlaceholderText(winrt::to_hstring(placeholder+"  Ctrl+F"));
    Automation::AutomationProperties::SetName(TransferQuery(),winrt::to_hstring(placeholder));
    if (!transferDelay_.IsRunning() && !composing_ && winrt::to_string(TransferQuery().Text())!=cmd.value) {
        loadingQuery_=true;
        TransferQuery().Text(winrt::to_hstring(cmd.value));
        loadingQuery_=false;
    }
}

void MainWindow::buildTransfers(PanelData const& data) {
    drawTransferSummary(data);
    auto const& totals=*data.transfers;
    transferRefreshIn_=totals.refresh;
    if (totals.refresh>0) transferView_=data;
    StackPanel tools;
    tools.Orientation(Orientation::Horizontal);
    tools.VerticalAlignment(VerticalAlignment::Center);
    tools.Spacing(6);
    std::vector<PanelCommand> sort,more,pages,choices;
    std::optional<PanelCommand> clear;
    for (auto const& cmd:data.actions) {
        if (cmd.tone=="tab" || cmd.tone=="activeTab") choices.push_back(cmd);
        else if (cmd.tone=="sort" || cmd.tone=="activeSort") sort.push_back(cmd);
        else if (cmd.tone=="clear") clear=cmd;
        else if (!cmd.prompt.empty()) boardSearch(cmd,"搜索本机下载");
        else if (cmd.icon.starts_with("chevron-")) pages.push_back(cmd);
        else more.push_back(cmd);
    }
    tools.Children().Append(transferMenu(sort,true,L"排序"));
    tools.Children().Append(transferMenu(more,false,L"更多下载操作"));
    boardTabs(choices,tools);
    if (clear) {
        Grid search;
        column(search); column(search,0);
        place(search,caption("“"+totals.query+"”  ·  "+totals.location,13),0);
        place(search,transferAction(*clear),1);
        LibraryRows().Children().Append(search);
    }
    for (auto const& row:data.rows) addTransferRow(row);
    if (!pages.empty()) {
        Grid page;
        column(page); column(page,0);
        place(page,caption(totals.location,13),0);
        StackPanel nav;
        nav.Orientation(Orientation::Horizontal);
        nav.Spacing(8);
        for (auto const& cmd:pages) nav.Children().Append(transferAction(cmd));
        place(page,nav,1);
        LibraryRows().Children().Append(page);
    }
}

void MainWindow::boardTabs(std::vector<PanelCommand> const& choices,StackPanel const& tools) {
    auto const spacing=6.;
    Grid toolbar;
    toolbar.ColumnSpacing(spacing);
    column(toolbar); column(toolbar,0);
    Border well;
    well.CornerRadius({19,19,19,19});
    well.BorderThickness({1,1,1,1});
    well.BorderBrush(desk::color(0xFFFFFF,105));
    well.Background(desk::color(0x235C69,22));
    well.Padding({2,2,2,2});
    well.HorizontalAlignment(HorizontalAlignment::Left);
    StackPanel tabs;
    tabs.Orientation(Orientation::Horizontal);
    Button previous{nullptr};
    Border selection{nullptr};
    auto last=lastTransferTab_;
    for (int n=0;n<static_cast<int>(choices.size());++n) {
        auto const& cmd=choices[n];
        auto key=transferAction(cmd);
        if (cmd.arg==last) previous=key;
        if (cmd.tone=="activeTab") currentTransferTab_=key;
        key.KeyDown([weak=get_weak(),choices,n,token=transferGeneration_](auto&&,auto&& args) {
            using K=Windows::System::VirtualKey;
            if ((args.Key()!=K::Left && args.Key()!=K::Right) || ::GetKeyState(VK_MENU)<0 ||
                ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_SHIFT)<0) return;
            auto self=weak.get();
            if (!self || self->busy_ || token!=self->transferGeneration_) return;
            args.Handled(true);
            const int next=n+(args.Key()==K::Left ? -1:1);
            if (next>=0 && next<static_cast<int>(choices.size())) self->performPanel(choices[next]);
        });
        if (cmd.tone=="activeTab") {
            lastTransferTab_=cmd.arg;
            Grid segment;
            selection=Border();
            selection.Background(key.Background());
            selection.BorderBrush(key.BorderBrush());
            selection.BorderThickness({1,1,1,1});
            selection.CornerRadius({16,16,16,16});
            selection.IsHitTestVisible(false);
            key.Background(desk::color(0,0));
            key.BorderBrush(desk::color(0,0));
            segment.Children().Append(selection);
            segment.Children().Append(key);
            tabs.Children().Append(segment);
        } else tabs.Children().Append(key);
    }
    well.Child(tabs);
    place(toolbar,well,0);
    place(toolbar,tools,1);
    LibraryRows().Children().Append(toolbar);
    if (selection && previous && previous!=currentTransferTab_ && glassMoves()) {
        // Only the background moves. Tab labels, focus and hit areas stay put.
        auto old=winrt::make_weak(previous);
        selection.Loaded([old,weak=get_weak()](auto&& sender,auto&&) {
            auto self=weak.get();
            auto origin=old.get();
            auto plate=sender.template as<Border>();
            if (!self || !origin || !origin.IsLoaded() || !self->glassMoves()) return;
            auto start=origin.TransformToVisual(plate).TransformPoint({0,0});
            plate.TranslationTransition(nullptr);
            plate.Translation({start.X+static_cast<float>((origin.ActualWidth()-plate.ActualWidth())/2),0,0});
            Vector3Transition settle;
            settle.Duration(240ms);
            plate.TranslationTransition(settle);
            plate.Translation({0,0,0});
        });
    }
}

void MainWindow::addTransferRow(PanelEntry const& row) {
    Border card;
    card.Style(desk::style(row.flags==1 ? L"PanelHighlight":usesGlass() ? L"GlassCard":L"PanelCard"));
    if (row.flags!=1) settingCards_.push_back(card);
    card.Padding({15,12,15,12});
    StackPanel body;
    body.Spacing(6);
    body.VerticalAlignment(VerticalAlignment::Center);
    auto title=caption(row.title,readingSize(row.state<0 ? 17:15),true);
    auto info=caption(row.info,readingSize(12));
    if (row.state<0) {
        title.TextAlignment(TextAlignment::Center);
        info.TextAlignment(TextAlignment::Center);
        body.Margin({0,14,0,14});
        body.Children().Append(title);
        body.Children().Append(info);
        card.Child(body);
    } else {
        Grid content;
        content.ColumnSpacing(13);
        column(content,56); column(content); column(content,0);
        Border cover;
        cover.CornerRadius({8,8,8,8});
        cover.Height(70);
        cover.VerticalAlignment(VerticalAlignment::Center);
        if (!row.cover.empty()) {
            Image art;
            art.Stretch(Media::Stretch::UniformToFill);
            cover.Child(art);
            showImage(art,row.cover);
        } else if (auto paper=jacketPrint(row.key)) cover.Background(paper);
        else cover.Child(desk::icon(L"hard-drive",24));
        place(content,cover,0);
        Grid heading;
        heading.ColumnSpacing(9);
        column(heading); column(heading,0);
        place(heading,title,0);
        auto badge=caption(row.statusLabel,12,true);
        badge.Style(desk::style(row.warning ? L"TransferWarning":L"TransferAccent"));
        place(heading,badge,1);
        body.Children().Append(heading);
        body.Children().Append(info);
        auto detail=caption(row.caption,readingSize(12));
        if (row.warning) detail.Style(desk::style(L"TransferWarning"));
        detail.Visibility(row.caption.empty() ? Visibility::Collapsed:Visibility::Visible);
        body.Children().Append(detail);
        ProgressBar meter;
        meter.Height(5);
        meter.Maximum(10000);
        setMeter(meter,row.state,row.fraction,row.listened);
        Automation::AutomationProperties::SetName(meter,
            hstring(row.state==4 ? L"收听进度 · ":L"下载进度 · ")+title.Text());
        body.Children().Append(meter);
        transferMeters_.push_back({info,detail,meter});
        place(content,body,1);
        StackPanel actions;
        actions.Orientation(Orientation::Horizontal);
        actions.Spacing(5);
        actions.VerticalAlignment(VerticalAlignment::Center);
        auto extra=row.actions.begin();
        if (extra!=row.actions.end() && extra->tone!="remove") {
            auto button=transferAction(*extra);
            desk::tip(button,winrt::to_hstring(extra->label)+L" · "+title.Text());
            actions.Children().Append(button);
            ++extra;
        }
        if (extra!=row.actions.end()) {
            std::vector<PanelCommand> more(extra,row.actions.end());
            actions.Children().Append(transferMenu(more,false,hstring(L"管理「")+title.Text()+L"」"));
        }
        place(content,actions,2);
        card.Child(content);
    }
    LibraryRows().Children().Append(card);
}

void MainWindow::refreshTransfers(PanelData const& data) {
    if (!transferView_ || !data.transfers || composing_ || transferDelay_.IsRunning()) return;
    auto const& previous=*transferView_;
    auto same=[](auto const& left,auto const& right) {
        return std::equal(left.begin(),left.end(),right.begin(),right.end(),[](auto const& a,auto const& b) {
            return a.label==b.label && a.action==b.action && a.badge==b.badge;
        });
    };
    bool stable=previous.value==data.value && same(previous.actions,data.actions) &&
        std::equal(previous.rows.begin(),previous.rows.end(),data.rows.begin(),data.rows.end(),
            [&](auto const& a,auto const& b) {
                return a.key==b.key && a.state==b.state && a.flags==b.flags && a.title==b.title &&
                       a.warning==b.warning && a.statusLabel==b.statusLabel && same(a.actions,b.actions);
            });
    if (!stable) {
        auto refreshed=data;
        // Only this panel generation may reuse its own cover bytes. Denied
        // or expired editions lose their images even when the ID is stable.
        for (auto& row:refreshed.rows) {
            if (row.state<=0 || row.state>=6 || !row.cover.empty()) continue;
            auto found=std::find_if(previous.rows.begin(),previous.rows.end(),[&](auto const& other){return other.key==row.key;});
            if (found!=previous.rows.end()) row.cover=found->cover;
        }
        refreshed.previous=previous.previous;
        refreshed.offset=static_cast<int64_t>(LibraryScroll().VerticalOffset());
        renderLibrary(refreshed);
        return;
    }
    drawTransferSummary(data);
    LibraryNote().Text(winrt::to_hstring(data.note));
    for (size_t i=0;i<transferMeters_.size() && i<data.rows.size();++i) {
        auto const& row=data.rows[i];
        auto const& view=transferMeters_[i];
        auto text=winrt::to_hstring(row.info);
        if (view.info.Text()!=text) {
            view.info.Text(text);
            ToolTipService::SetToolTip(view.info,box_value(text));
        }
        auto detail=winrt::to_hstring(row.caption);
        if (view.caption.Text()!=detail) {
            view.caption.Text(detail);
            view.caption.Visibility(detail.empty() ? Visibility::Collapsed:Visibility::Visible);
            ToolTipService::SetToolTip(view.caption,box_value(detail));
        }
        setMeter(view.meter,row.state,row.fraction,row.listened);
    }
    transferRefreshIn_=data.transfers->refresh;
    if (!transferRefreshIn_) transferView_.reset();
}
}
