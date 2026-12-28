#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include "Interface.h"
#include <cmath>
#include <cstring>
#include <winrt/Microsoft.UI.Xaml.Documents.h>
#include <winrt/Microsoft.UI.Input.h>
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;
using Key = Windows::System::VirtualKey;

struct FinderMotion {
    motion::Spring focus, pointer, brightness;
    motion::Spring slide, lift;
    Windows::Foundation::Point goal{};
    Microsoft::UI::Dispatching::DispatcherQueueTimer artTime{nullptr};
    Media::Imaging::WriteableBitmap art{nullptr};
    motion::Clock::time_point artTick{};
    bool illustrated{}, scanning{};
    motion::Clock::time_point scanBegan{};
    motion::Clock::time_point tick{}, wave{};
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
    double target{};
    bool inside{}, requested{};
    uint64_t ticket{};
    std::vector<Button> choices;
    std::vector<std::function<void()>> remove;
    bool changing{}, deletionKey{};
};

namespace {
bool within(DependencyObject target, FrameworkElement const& view) {
    while (target) {
        if (target==view) return true;
        target=Media::VisualTreeHelper::GetParent(target);
    }
    return false;
}

void enter(FrameworkElement const& view,float x,float y,int delay=0) {
    using namespace Media::Animation;
    view.TranslationTransition(nullptr);
    view.OpacityTransition(nullptr);
    view.Translation({x,y,0});
    view.Opacity(0.40);
    Vector3Transition motion;
    motion.Duration(std::chrono::milliseconds(230+delay));
    ScalarTransition fade;
    fade.Duration(std::chrono::milliseconds(150+delay));
    view.TranslationTransition(motion);
    view.OpacityTransition(fade);
    view.Translation({0,0,0});
    view.Opacity(1);
}
}

void MainWindow::setupFinder() {
    finder_=std::make_shared<FinderMotion>();
    setupCatalogFooter();
    auto weak=get_weak();
    finder_->artTime=Root().DispatcherQueue().CreateTimer();
    finder_->artTime.Interval(16ms);
    finder_->artTime.Tick([weak](auto&& timer,auto&&){
        if (auto self=weak.get()) self->drawSearchArt();
        else timer.Stop();
    });
    EmptySearchArt().PointerMoved([weak](auto&&,auto&& e) {
        if (auto self=weak.get();self && !self->finder_->scanning && self->glassMoves() && self->usesGlass()) {
            auto view=self->EmptySearchArt();
            const auto p=e.GetCurrentPoint(view).Position();
            const double x=(p.X/std::max(1.,view.ActualWidth())-0.5)/0.35;
            const double y=(p.Y/std::max(1.,view.ActualHeight())-0.5)/0.43;
            auto& f=*self->finder_;
            f.goal={static_cast<float>(std::clamp(x,-1.,1.)),static_cast<float>(std::clamp(y,-1.,1.))};
            if (!f.artTime.IsRunning()) self->drawSearchArt();
        }
    });
    EmptySearchArt().PointerExited([weak](auto&&,auto&&) {
        if (auto self=weak.get()) { self->finder_->goal={}; self->drawSearchArt(); }
    });
    ResultsPort().SizeChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get();self && self->finder_->illustrated) self->drawSearchArt();
    });
    finder_->timer=Root().DispatcherQueue().CreateTimer();
    finder_->timer.Interval(16ms);
    finder_->timer.Tick([weak](auto&& timer,auto&&) {
        if (auto self=weak.get()) self->refreshFinder();
        else timer.Stop();
    });
    auto track=[weak](auto&&, auto&& e) {
        if (auto self=weak.get();self && self->glassMoves() && self->usesGlass()) {
            auto& f=*self->finder_;
            auto view=self->FindWell();
            f.target=std::clamp(e.GetCurrentPoint(view).Position().X/std::max(1.,view.ActualWidth()),0.,1.);
            if (!f.inside && f.brightness.value<0.02) f.pointer={f.target,0.};
            f.inside=true;
            if (!f.timer.IsRunning()) self->refreshFinder();
        }
    };
    FindWell().PointerEntered(track);
    FindWell().AddHandler(UIElement::PointerMovedEvent(),box_value<Input::PointerEventHandler>(track),true);
    FindWell().PointerExited([weak](auto&&,auto&&) {
        if (auto self=weak.get()) { self->finder_->inside=false; self->refreshFinder(); }
    });
    SearchBox().GotFocus([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->refreshFinder(true);
    });
    SearchBox().LostFocus([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->refreshFinder();
    });
    SearchBox().TextChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->refreshFinder();
    });
    FindWell().SizeChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get()) { self->layoutCatalog(); self->refreshFinder(); }
    });
    ShelfContent().SizeChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get()) {
            self->hideHistory();
            self->layoutCatalog();
        }
    });
    BrowserView().RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),[weak](auto&&,auto&&) {
        if (auto self=weak.get();self && self->BrowserView().Visibility()!=Visibility::Visible) {
            self->finder_->inside=false;
            self->hideHistory();
            self->refreshFinder();
        }
    });
    Root().AddHandler(UIElement::PointerPressedEvent(),box_value<Input::PointerEventHandler>(
        [weak](auto&&,Input::PointerRoutedEventArgs const& e) {
            auto self=weak.get();
            if (!self || self->BrowserView().Visibility()!=Visibility::Visible) return;
            auto from=e.OriginalSource().try_as<DependencyObject>();
            if (within(from,self->FindWell())) {
                if (e.GetCurrentPoint(self->Root()).Properties().IsLeftButtonPressed()) self->showHistory(false);
            } else if (!within(from,self->FindPalette()) && !within(from,self->SearchHistory())) {
                self->hideHistory();
            }
        }),true);
    ManageHistory().Click([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->requestPanel("search.history",{},{},self->currentSection()==AUD_DOWNLOADS ? 1:0);
    });
    // Deletion returns focus to the editor while the new row tokens are
    // fetched. Swallow only repeats of the key that removed a history row.
    Root().PreviewKeyDown([weak](auto&&,auto&& e) {
        if (auto self=weak.get();self && self->finder_->requested) {
            if (!e.KeyStatus().WasKeyDown) self->finder_->deletionKey=false;
            else if (e.Key()==Key::Delete && self->finder_->deletionKey) e.Handled(true);
        }
    });
    FindPalette().KeyDown([weak](auto&&,auto&& e) {
        if (auto self=weak.get();self && self->moveInHistory(e.Key())) e.Handled(true);
    });
    Root().GotFocus([weak](auto&&,RoutedEventArgs const& e) {
        auto self=weak.get();
        if (!self || !self->finder_->requested) return;
        auto next=e.OriginalSource().try_as<DependencyObject>();
        if (!within(next,self->FindWell()) && !within(next,self->FindPalette()) && !within(next,self->SearchHistory()))
            self->hideHistory();
    });
    Activated([weak](auto&&,auto&& args) {
        if (auto self=weak.get();self && args.WindowActivationState()==WindowActivationState::Deactivated) {
            self->finder_->inside=false;
            self->hideHistory();
            self->refreshFinder();
        }
    });
}

void MainWindow::refreshFinder(bool sweep) {
    if (!finder_) return;
    auto& f=*finder_;
    if (!glass_ || !FindWell().IsLoaded() || BrowserView().Visibility()!=Visibility::Visible ||
        compact_ || FindWell().ActualWidth()<40) {
        f.timer.Stop();
        f.tick=f.wave={};
        return;
    }
    const bool focused=SearchBox().FocusState()!=FocusState::Unfocused;
    const bool hint=SearchBox().Text().empty() && FindWell().ActualWidth()>=345 && !focused;
    FindHint().Visibility(hint ? Visibility::Visible:Visibility::Collapsed);
    const bool moves=usesGlass() && glassMoves();
    if (sweep && moves) f.wave=motion::Clock::now();
    auto dt=motion::elapsed(f.tick);
    bool live=f.focus.step(focused?1:0,dt,moves,AUD_SPRING_CONTROL);
    live|=f.brightness.step(f.inside?1:0,dt,moves,f.inside ? AUD_SPRING_LIGHT:AUD_SPRING_LEAVE);
    live|=f.pointer.step(f.target,dt,moves && f.inside,AUD_SPRING_LIGHT);
    float wave=0;
    if (f.wave!=motion::Clock::time_point{}) {
        wave=std::chrono::duration<float>(motion::Clock::now()-f.wave).count()/0.47f;
        if (!moves || wave>=1) { wave=0; f.wave={}; }
        else live=true;
    }
    auto phase=moves ? static_cast<float>(f.focus.value):0.f;
    FindGlyph().CenterPoint({9,9,0});
    FindGlyph().Scale({1+0.10f*phase,1+0.10f*phase,1});
    FindGlyph().Rotation(-8.f*phase);
    if (usesGlass()) paintFinder({static_cast<float>(f.focus.value),static_cast<float>(f.pointer.value),
                                  static_cast<float>(f.brightness.value),wave},live);
    else FindFace().BorderThickness(focused ? Thickness{2,2,2,2}:Thickness{1,1,1,1});
    if (live) { if (!f.timer.IsRunning()) f.timer.Start(); }
    else { f.timer.Stop(); f.tick={}; }
}

void MainWindow::layoutCatalog() {
    if (!finder_) return;
    double width=BrowseHeader().ActualWidth();
    if (width<80) return;
    layoutFooter();
    const bool local=LocalOptions().Visibility()==Visibility::Visible;
    const bool modes=SearchModes().Visibility()==Visibility::Visible || PersonBack().Visibility()==Visibility::Visible;
    const bool two=width<(local ? (modes ? 735:482):702);
    const bool filters=ProgressModes().Visibility()==Visibility::Visible;
    Grid::SetRow(ProgressModes(),two ? 1:0);
    Grid::SetColumn(ProgressModes(),two ? 0:1);
    Grid::SetColumnSpan(ProgressModes(),two ? 3:1);
    ProgressModes().HorizontalAlignment(two || !modes || (!local && OrderBar().Visibility()!=Visibility::Visible) ?
        HorizontalAlignment::Left : HorizontalAlignment::Center);
    CatalogBar().RowSpacing(two && filters ? 7:0);
    HomeStack().Margin({0,local && featured_ ? (two && filters ? 85.:44.) : 0.,0,0});
    if (finder_->requested && FindWell().IsLoaded() && FindWell().ActualWidth()>0) {
        auto source=FindWell().TransformToVisual(Root()).TransformPoint({});
        auto start=BrowseHeader().TransformToVisual(Root()).TransformPoint({});
        double w=std::min(width,std::clamp(FindWell().ActualWidth()+16.,336.,446.));
        double x=std::clamp(source.X-8.,double(start.X),double(start.X)+(width-w));
        FindPalette().Width(w);
        FindPalette().Margin({x,source.Y+FindWell().ActualHeight()-1,0,0});
    }
    queueGlass();
}

void MainWindow::showDensityChoices() {
    const bool active=!demo_ && currentSection()==AUD_CATALOG && !people_ && !rows_.empty();
    DensityButton().IsEnabled(active);
    if (!active) return;
    MenuFlyout menu;
    const auto current=grid_ ? style_.cover:0;
    for (auto [width,name]:std::vector<std::pair<uint32_t,wchar_t const*>>{
        {0,L"列表"},{100,L"紧凑封面"},{124,L"标准封面"},{156,L"大封面"}}) {
        if (width==100) menu.Items().Append(MenuFlyoutSeparator{});
        const bool checked=width==current;
        MenuFlyoutItem item;
        item.Text((checked ? hstring(L"✓  "):hstring{})+name);
        item.IsEnabled(!checked);
        if (checked) desk::tip(DensityButton(),hstring(L"列表和封面大小 · ")+name);
        item.Click([weak=get_weak(),width](auto&&,auto&&) {
            auto self=weak.get();
            if (!self || self->busy_ || self->composing_ || self->demo_ || self->people_ ||
                self->BrowserView().Visibility()!=Visibility::Visible ||
                self->currentSection()!=AUD_CATALOG || !self->ReloadButton().IsEnabled()) return;
            self->requestPanel("layout",width ? "cover."+std::to_string(width):"0",{},AUD_CATALOG);
        });
        menu.Items().Append(item);
    }
    DensityButton().Flyout(menu);
    if (!usesGlass() && !catalogContrast_)
        LayoutCapsule().Background(desk::color(Root().ActualTheme()==ElementTheme::Dark ? 0x23303A:0xF0F4F6));
    queueGlass();
}

void MainWindow::openContributor(size_t row) {
    if (busy_ || !people_ || !ReloadButton().IsEnabled() || row>=rows_.size() || contributor_) return;
    auto const& r=rows_[row];
    contributor_=Contributor{r.id,r.title,winrt::to_string(SearchBox().Text()),people_,originHere(),{}};
    contributor_->directory.book=r.id;
    switching_=true;
    SearchBox().Text(L"");
    switching_=false;
    filters_=searchMode_=0;
    request(0);
}

void MainWindow::returnToPeople() {
    if (busy_ || !contributor_) return;
    auto origin=std::move(*contributor_);
    contributor_.reset();
    searchMode_=origin.mode;
    filters_=origin.directory.filter;
    switching_=true;
    SearchBox().Text(winrt::to_hstring(origin.query));
    switching_=false;
    returning_=std::move(origin.directory);
    request(returning_->page);
}

bool MainWindow::leaveSearchLayer() {
    if (finder_ && finder_->requested) {
        hideHistory();
        SearchBox().Focus(FocusState::Keyboard);
    } else if (contributor_) {
        if (!SearchBox().Text().empty()) SearchBox().Text(L"");
        else returnToPeople();
    } else if (searchOrigin_) endSearch();
    else return false;
    return true;
}


void MainWindow::setSearchArt(bool show,bool scanning) {
    if (!finder_) return;
    auto& f=*finder_;
    f.illustrated=show;
    f.artTime.Stop();
    f.scanning=show && scanning;
    if (f.scanning) f.scanBegan=motion::Clock::now();
    f.artTime.Interval(f.scanning ? 40ms:16ms);
    f.slide=f.lift={};
    f.goal={};
    f.artTick={};
    drawSearchArt();
    if (f.scanning && glassMoves()) enter(EmptyPanel(),0,6);
}

void MainWindow::drawSearchArt() {
    if (!finder_) return;
    auto& f=*finder_;
    const bool visible=f.illustrated && EmptyPanel().Visibility()==Visibility::Visible && glassLayout()
        && ResultsPort().ActualHeight()>=(f.scanning ? 140:200) && BrowserView().Visibility()==Visibility::Visible;
    EmptySearchArt().Visibility(visible ? Visibility::Visible:Visibility::Collapsed);
    if (f.scanning) {
        ShelfProgress().IsActive(!visible);
        ShelfProgress().Visibility(visible ? Visibility::Collapsed:Visibility::Visible);
    } else if (f.illustrated) EmptyPlate().Visibility(visible ? Visibility::Collapsed:Visibility::Visible);
    if (!visible) {
        f.artTime.Stop();
        f.art=nullptr;
        EmptySearchArt().Source(nullptr);
        return;
    }
    const double w=ResultsPort().ActualHeight()>=255 ? 180:116;
    EmptySearchArt().Width(w);
    EmptySearchArt().Height(w*0.6);
    const auto dt=motion::elapsed(f.artTick);
    const bool moving=glassMoves() && usesGlass();
    const bool x=f.slide.step(moving ? f.goal.X:0.,dt,moving,AUD_SPRING_NAV);
    const bool y=f.lift.step(moving ? f.goal.Y:0.,dt,moving,AUD_SPRING_NAV);
    const float phase=f.scanning ? std::chrono::duration<float>(motion::Clock::now()-f.scanBegan).count():0.f;
    const bool scan=moving && f.scanning && phase<7.8f && !compact_ && AppWindow().IsVisible();
    if (x || y || scan) { if (!f.artTime.IsRunning()) f.artTime.Start(); }
    else { f.artTime.Stop(); f.artTick={}; }
    const auto night=Root().ActualTheme()==ElementTheme::Dark ? 1u:0u;
    std::unique_ptr<AudImage,decltype(&aud_image_free)> art(
        scan ? aud_glass_searching(phase,night):
        aud_glass_catalog(static_cast<float>(f.slide.value),static_cast<float>(f.lift.value),night),aud_image_free);
    if (!art || aud_image_size(art.get())!=480*288*4) return;
    if (!f.art) {
        f.art=Media::Imaging::WriteableBitmap(480,288);
        EmptySearchArt().Source(f.art);
    }
    std::memcpy(f.art.PixelBuffer().data(),aud_image_bytes(art.get()),aud_image_size(art.get()));
    f.art.Invalidate();
}

void MainWindow::showHistory(bool explicitRequest) {
    if (!finder_ || busy_ || demo_ || contributor_ || composing_ || compact_ ||
        BrowserView().Visibility()!=Visibility::Visible || LibraryOverlay().Visibility()==Visibility::Visible ||
        (!explicitRequest && !SearchBox().Text().empty()) || finder_->requested) return;
    finder_->requested=true;
    Request read;
    read.action=Action::Hints;
    read.proof=++finder_->ticket;
    read.operation="search.history";
    read.at=currentSection()==AUD_DOWNLOADS ? 1:0;
    enqueue(std::move(read));
}

void MainWindow::hideHistory() {
    if (!finder_ || !finder_->requested) return;
    ++finder_->ticket;
    finder_->requested=false;
    finder_->deletionKey=false;
    finder_->choices.clear();
    finder_->remove.clear();
    finder_->changing=false;
    FindPalette().Visibility(Visibility::Collapsed);
    FindPalette().Background(nullptr);
    FindHistoryRows().Children().Clear();
    FindRoutes().Children().Clear();
    FindRoutes().ColumnDefinitions().Clear();
    FindPaletteTitle().Text(L"");
    FindHistoryHint().Text(L"");
    queueGlass();
}

void MainWindow::fillHistory(Request const& job,Result const& result) {
    if (!finder_ || !finder_->requested || job.proof!=finder_->ticket) return;
    if (busy_ || composing_ || !result.error.empty() || (currentSection()==AUD_DOWNLOADS)!=((job.at&1)!=0) ||
        BrowserView().Visibility()!=Visibility::Visible || LibraryOverlay().Visibility()==Visibility::Visible) {
        hideHistory();
        if (!result.error.empty()) Status().Text(winrt::to_hstring(result.error));
        return;
    }
    const bool replacing=job.operation=="search.remove";
    auto& choices=finder_->choices;
    if (replacing) {
        finder_->changing=false;
        finder_->remove.clear();
        choices.clear();
        FindHistoryRows().Children().Clear();
        FindRoutes().Children().Clear();
        FindRoutes().ColumnDefinitions().Clear();
    }
    auto weak=get_weak();
    auto const& p=result.panel;
    FindPaletteTitle().Text(winrt::to_hstring(p.title));
    auto count=static_cast<size_t>(std::clamp((ShelfContent().ActualHeight()-250.)/43.,1.,5.));
    for (auto const& row:p.rows) {
        if (row.actions.empty() || row.actions.front().action!="search.choose") continue;
        Button option;
        option.Style(desk::style(L"Quiet"));
        option.HorizontalAlignment(HorizontalAlignment::Stretch);
        option.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        option.CornerRadius({13,13,13,13});
        option.Padding({10,4,10,4});
        option.Height(39);
        Grid content;
        content.ColumnSpacing(11);
        for (int i=0;i<3;++i) {
            ColumnDefinition column;
            if (i!=1) column.Width({1,GridUnitType::Auto});
            content.ColumnDefinitions().Append(column);
        }
        auto clock=desk::icon(L"history",15);
        clock.Opacity(0.72);
        content.Children().Append(clock);
        TextBlock term,scope;
        term.Text(winrt::to_hstring(row.title));
        term.TextTrimming(TextTrimming::CharacterEllipsis);
        scope.Style(desk::style(L"Note"));
        scope.Text(winrt::to_hstring(row.info));
        Grid::SetColumn(term,1);
        Grid::SetColumn(scope,2);
        content.Children().Append(term);
        content.Children().Append(scope);
        option.Content(content);
        desk::label(option,term.Text()+L" · "+scope.Text());
        option.Click([weak,command=row.actions.front()](auto&&,auto&&) {
            if (auto self=weak.get();self && !self->finder_->changing)
                self->requestPanel(command.action,command.key,{},command.arg);
        });
        Grid line;
        line.ColumnDefinitions().Append(ColumnDefinition{});
        ColumnDefinition tail;
        tail.Width({1,GridUnitType::Auto});
        line.ColumnDefinitions().Append(tail);
        line.Children().Append(option);
        if (row.actions.size()>1 && row.actions[1].action=="search.remove") {
            Button cross;
            cross.Style(desk::style(L"Quiet"));
            cross.Content(box_value(hstring(L"×")));
            cross.FontSize(18);
            cross.Width(31);
            cross.Height(31);
            cross.Padding(Thickness{});
            cross.VerticalAlignment(VerticalAlignment::Center);
            Grid::SetColumn(cross,1);
            desk::label(cross,L"移除搜索记录 · "+term.Text()+L" (Delete)");
            auto erase=[weak,command=row.actions[1],index=choices.size(),proof=job.proof] {
                auto self=weak.get();
                if (!self || self->busy_ || self->composing_ || self->finder_->changing ||
                    !self->finder_->requested || self->finder_->ticket!=proof) return;
                self->finder_->changing=true;
                Request read;
                read.action=Action::Hints;
                read.proof=++self->finder_->ticket;
                read.operation=command.action;
                read.at=command.arg;
                read.item=command.key;
                if (self->finder_->choices[index].FocusState()==FocusState::Keyboard)
                    read.index=static_cast<uint32_t>(index+1);
                self->SearchBox().Focus(FocusState::Programmatic);
                self->enqueue(std::move(read));
            };
            finder_->remove.emplace_back(erase);
            cross.Click([erase](auto&&,auto&&) { erase(); });
            line.Children().Append(cross);
        } else finder_->remove.emplace_back();
        FindHistoryRows().Children().Append(line);
        choices.push_back(option);
        if (choices.size()>=count) break;
    }
    if (!replacing && downloadSmoke_ && catalogStep_==11 && (choices.size()!=2 || p.rows.front().title!="林" ||
        p.rows.front().info!="作者" || p.rows.back().title!="海")) ExitProcess(204);
    bool empty=choices.empty();
    FindHistoryHint().Visibility(empty?Visibility::Visible:Visibility::Collapsed);
    if (empty) FindHistoryHint().Text(p.rows.empty() ? winrt::to_hstring(p.note) : L"按回车或打开搜索结果后，关键词会出现在这里。");
    FindSeparator().Visibility(offline_ ? Visibility::Collapsed:Visibility::Visible);
    FindRoutes().Visibility(offline_ ? Visibility::Collapsed:Visibility::Visible);
    if (!offline_) {
        for (auto [label,mode]: std::vector<std::pair<wchar_t const*,uint32_t>>{
            {L"书目",0},{L"作者",256},{L"演播者",512},{L"本机",3}}) {
            Button route;
            route.Style(desk::style(usesGlass()?L"GlassChoice":L"SoftAction"));
            route.Content(box_value(hstring(label)));
            route.FontSize(13);
            route.Padding({2,5,2,5});
            route.HorizontalAlignment(HorizontalAlignment::Stretch);
            Grid::SetColumn(route,static_cast<int>(FindRoutes().ColumnDefinitions().Size()));
            FindRoutes().ColumnDefinitions().Append(ColumnDefinition{});
            desk::label(route,hstring(L"搜索 · ")+label+L" (Ctrl+"+
                      winrt::to_hstring(FindRoutes().ColumnDefinitions().Size())+L")");
            route.Click([weak,mode](auto&&,auto&&) {
                if (auto self=weak.get()) {
                    self->changeSearch(mode,self->SearchBox().Text(),false);
                    self->SearchBox().Focus(FocusState::Keyboard);
                }
            });
            FindRoutes().Children().Append(route);
            choices.push_back(route);
        }
    }
    layoutCatalog();
    FindPalette().Visibility(Visibility::Visible);
    glassPopup(FindPalette());
    if (replacing && job.index && !finder_->remove.empty()) {
        const size_t i=std::min<size_t>(job.index-1,finder_->remove.size()-1);
        choices[i].Focus(FocusState::Keyboard);
    }
    if (!replacing && glassMoves()) enter(FindPalette(),0,-8);
    queueGlass();
    if (downloadSmoke_ && catalogStep_==11) {
        if (!replacing) snapshot(L"suggest");
        else {
            if (p.rows.size()!=1 || p.rows.front().title!="海" || !leaveSearchLayer()) ExitProcess(207);
            changeSearch(0,L"遗失的群岛",false);
        }
    }
}

bool MainWindow::moveInHistory(Key key) {
    if (!finder_ || !finder_->requested) return false;
    if (key==Key::Escape) return leaveSearchLayer();
    if (key!=Key::Down && key!=Key::Up && key!=Key::Left && key!=Key::Right && key!=Key::Delete) return false;
    auto& choices=finder_->choices;
    int n=static_cast<int>(choices.size());
    if (!n) return false;
    int i=-1;
    for (int k=0;k<n;++k) if (choices[k].FocusState()!=FocusState::Unfocused) i=k;
    if (key==Key::Delete) {
        if (::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return false;
        if (i<0 || static_cast<size_t>(i)>=finder_->remove.size() || !finder_->remove[i]) return false;
        // The callback may invalidate the existing generation.
        auto erase=finder_->remove[i];
        finder_->deletionKey=true;
        erase();
        return true;
    }
    if (key==Key::Left || key==Key::Right) {
        const int routes=static_cast<int>(FindRoutes().Children().Size());
        if (!routes || i<n-routes) return false;
        i=n-routes+((i-(n-routes)+(key==Key::Right ? 1:-1)+routes)%routes);
    } else if (key==Key::Up && i<0) return false;
    else i+=key==Key::Down ? 1:-1;
    if (i<0) SearchBox().Focus(FocusState::Keyboard);
    else choices[std::min(n-1,i)].Focus(FocusState::Keyboard);
    return true;
}

void MainWindow::markMatch(TextBlock const& label,std::vector<AudTextMatch> const& marks) {
    using namespace Microsoft::UI::Xaml::Documents;
    label.TextHighlighters().Clear();
    if (marks.empty() || !matchText_ || !matchFill_) return;
    // Shared brushes also recolor highlights already visible when the
    // window changes theme. No query, reload or scroll reset is needed.
    TextHighlighter highlighter;
    highlighter.Background(matchFill_);
    highlighter.Foreground(matchText_);
    for (auto const& span:marks) {
        if (span.start+span.length<=label.Text().size())
            highlighter.Ranges().Append({static_cast<int32_t>(span.start),static_cast<int32_t>(span.length)});
    }
    if (highlighter.Ranges().Size()) label.TextHighlighters().Append(highlighter);
}

void MainWindow::revealResults(int direction) {
    if (!glassMoves() || ResultsPort().ActualHeight()<1) return;
    enter(ResultsPort(),direction*16.f,direction ? 0.f:9.f);
}

// Isolated --download-smoke journey. All calls use the real selection,
// query, cursor and contributor handlers. No desktop input is injected.
void MainWindow::previewCatalog() {
    if (section_==discoverSection) {
        if (LibraryOverlay().Visibility()==Visibility::Visible || BrowserView().Visibility()!=Visibility::Visible)
            ExitProcess(232);
        switch (discoveryStep_++) {
        case 0:
            if (!grid_ || rows_.empty() || ShuffleDiscovery().Visibility()!=Visibility::Visible ||
                Heading().Text()!=L"发现") ExitProcess(233);
            snapshot(L"discover");
            break;
        case 1:
            if (!grid_ || discoverTab_!=1 || rows_.empty()) ExitProcess(234);
            commitTab(1,2);
            break;
        case 2:
            if (people_!=256 || grid_ || rows_.size()!=6) ExitProcess(235);
            openContributor(0);
            break;
        case 3:
            if (!contributor_ || !grid_ || rows_.size()!=4) ExitProcess(236);
            returnToPeople();
            break;
        case 4:
            if (contributor_ || people_!=256 || selectedBook()!=0) ExitProcess(237);
            commitTab(1,3);
            break;
        case 5:
            if (people_!=512 || grid_ || rows_.size()!=5) ExitProcess(238);
            selectSection(AUD_CATALOG);
            break;
        default: ExitProcess(239);
        }
        return;
    }
    switch (catalogStep_++) {
    case 0:
        if (rows_.size()!=24 || !grid_ || !Next().IsEnabled()) ExitProcess(187);
        BookGrid().SelectedIndex(1);
        snapshot(L"catalog");
        break;
    case 1:
        if (rows_.size()!=6 || index_!=1 || !Previous().IsEnabled()) ExitProcess(188);
        BookGrid().SelectedIndex(2);
        SearchBox().Focus(FocusState::Keyboard);
        changeSearch(0,L"海",true);
        break;
    case 2:
        if (!searchOrigin_ || !grid_ || rows_.size()!=2) ExitProcess(189);
        // Verify a new search uses the grid, then persist an explicit list.
        requestPanel("layout","0",{},AUD_CATALOG);
        break;
    case 3:
        if (grid_ || rows_.size()!=8 || rows_[0].titleMatches.empty() || rows_[0].creditMatches.empty()) ExitProcess(190);
        BookList().SelectedIndex(0);
        snapshot(L"matches");
        break;
    case 4:
        if (rows_.size()!=3 || filters_!=2 || !InProgress().IsChecked().Value()) ExitProcess(191);
        BookList().SelectedIndex(1);
        snapshot(L"filtered");
        break;
    case 5:
        if (people_!=256 || grid_ || rows_.size()!=6 || !rows_[3].portrait) ExitProcess(192);
        BookList().SelectedIndex(0);
        snapshot(L"authors");
        break;
    case 6:
        if (!contributor_ || people_ || !grid_ || rows_.size()!=4 || !SearchBox().Text().empty()) ExitProcess(193);
        BookGrid().SelectedIndex(2);
        snapshot(L"works");
        break;
    case 7:
        if (!contributor_ || grid_ || rows_.size()!=1 || rows_.front().title!="潮汐档案") ExitProcess(194);
        if (!leaveSearchLayer()) ExitProcess(195);
        break;
    case 8:
        if (!contributor_ || rows_.size()!=4 || selectedBook()!=2 || !leaveSearchLayer()) ExitProcess(196);
        break;
    case 9:
        if (contributor_ || people_!=256 || selectedBook()!=0 || SearchBox().Text()!=L"林") ExitProcess(197);
        endSearch();
        break;
    case 10:
        if (index_!=1 || selectedBook()!=2 || searchOrigin_ || people_ || !grid_) ExitProcess(198);
        SearchBox().Focus(FocusState::Keyboard);
        showHistory(true);
        break;
    case 11:
        if (!rows_.empty() || EmptyPanel().Visibility()!=Visibility::Visible) ExitProcess(199);
        snapshot(L"nomatches");
        break;
    case 12:
        if (index_!=1 || selectedBook()!=2 || searchOrigin_) ExitProcess(200);
        request(0);
        break;
    case 13:
        if (!grid_ || rows_.size()!=24) ExitProcess(201);
        BookGrid().UpdateLayout();
        BookGrid().ScrollIntoView(BookGrid().Items().GetAt(10),ScrollIntoViewAlignment::Leading);
        snapshot(L"position");
        break;
    case 14:
        if (people_!=512 || grid_ || rows_.size()!=5) ExitProcess(208);
        BookList().SelectedIndex(0);
        snapshot(L"voices");
        break;
    case 15:
        if (!contributor_ || contributor_->mode!=512 || rows_.size()!=2 || !leaveSearchLayer()) ExitProcess(209);
        break;
    case 16:
        if (contributor_ || people_!=512 || selectedBook()!=0) ExitProcess(210);
        endSearch();
        break;
    case 17:
        if (!grid_ || index_ || rows_.empty() || rows_.front().id!="10000000-0000-4000-8000-000000000043") ExitProcess(211);
        snapshot(L"bindings");
        break;
    default: ExitProcess(202);
    }
}
}
