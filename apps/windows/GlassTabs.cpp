#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include "Interface.h"
#include <array>
#include <cmath>
#include <winrt/Microsoft.UI.Input.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Toggle=Primitives::ToggleButton;

namespace {
struct Segment {
    Grid bar{nullptr};
    Border lens{nullptr};
    std::vector<Toggle> options;
    motion::Spring left,width;
    motion::Clock::time_point tick{};
    int selected{-1};
    bool live{},pressed{},dragging{};
    double down{};
    uint32_t pointer{};
    uint64_t gesture{};

    int hit(Windows::Foundation::Point point) const {
        if (point.Y<0 || point.Y>bar.ActualHeight()) return -1;
        for (size_t i=0;i<options.size();++i) {
            auto const& option=options[i];
            if (option.Visibility()!=Visibility::Visible || !option.IsEnabled()) continue;
            auto start=option.TransformToVisual(bar).TransformPoint({}).X;
            if (point.X>=start && point.X<=start+option.ActualWidth()) return static_cast<int>(i);
        }
        return -1;
    }
};
}

struct GlassTabs {
    std::array<Segment,6> segments;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
};

void MainWindow::setupTabs() {
    tabs_=std::make_shared<GlassTabs>();
    auto weak=get_weak();
    tabs_->timer=Root().DispatcherQueue().CreateTimer();
    tabs_->timer.Interval(std::chrono::milliseconds(16));
    tabs_->timer.Tick([weak](auto&& timer,auto&&) {
        auto self=weak.get();
        if (!self || !self->tabs_) { timer.Stop(); return; }
        bool running=false;
        for (size_t i=0;i<self->tabs_->segments.size();++i) {
            auto& segment=self->tabs_->segments[i];
            if (segment.live) self->drawTab(i);
            running|=segment.live;
        }
        if (!running) timer.Stop();
    });
    auto bind=[&](size_t group,Grid const& bar,Border const& lens,std::vector<Toggle> options) {
        auto& info=tabs_->segments[group];
        info.bar=bar;
        info.lens=lens;
        info.options=std::move(options);
        lens.BorderThickness({1,1,1,1});
        lens.BorderBrush(desk::color(0x159982,75));
        auto layout=[weak,group](auto&&,auto&&) {
            if (auto self=weak.get()) { self->drawTab(group,true); self->queueGlass(); }
        };
        bar.Loaded(layout);
        bar.SizeChanged(layout);
        if (group==3 || group==4) {
            bar.RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),layout);
            AlbumView().RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),layout);
            AlbumDirectory().RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),layout);
            RoomBody().RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),layout);
        }
        bar.Unloaded([weak,group](auto&&,auto&&) {
            if (auto self=weak.get();self && self->tabs_) {
                auto& item=self->tabs_->segments[group];
                item.pressed=item.dragging=item.live=false;
                item.width={};
            }
        });
        for (int i=0;i<static_cast<int>(info.options.size());++i) {
            auto const& button=info.options[i];
            button.Click([weak,group,i](auto&&,auto&&) {
                if (auto self=weak.get();self && self->tabs_) {
                    auto& item=self->tabs_->segments[group];
                    if (item.dragging) item.options[i].IsChecked(i==item.selected);
                    else self->commitTab(group,i);
                }
            });
            button.KeyDown([weak,group,i](auto&&,auto&& args) {
                using Key=Windows::System::VirtualKey;
                if ((args.Key()!=Key::Left && args.Key()!=Key::Right) || ::GetKeyState(VK_MENU)<0 ||
                    ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_SHIFT)<0) return;
                auto self=weak.get();
                if (!self || !self->tabs_) return;
                auto& item=self->tabs_->segments[group];
                int count=static_cast<int>(item.options.size());
                const int step=args.Key()==Key::Left ? -1:1;
                for (int n=1;n<count;++n) {
                    int index=(i+step*n+count)%count;
                    auto const& next=item.options[index];
                    if (!next.IsEnabled() || next.Visibility()!=Visibility::Visible) continue;
                    args.Handled(true);
                    next.Focus(FocusState::Keyboard);
                    self->commitTab(group,index);
                    break;
                }
            });
        }
        auto observe=[bar,weak,group](RoutedEvent const& event,int mode) {
            bar.AddHandler(event,box_value<Input::PointerEventHandler>([weak,group,mode](auto&&,auto&& args) {
                auto self=weak.get();
                if (!self || !self->tabs_ || !self->glassLayout()) return;
                auto& item=self->tabs_->segments[group];
                auto point=args.GetCurrentPoint(item.bar).Position();
                if (mode==0) {
                    auto contact=args.GetCurrentPoint(item.bar);
                    if (item.pressed || (contact.PointerDeviceType()==Microsoft::UI::Input::PointerDeviceType::Mouse &&
                        !contact.Properties().IsLeftButtonPressed())) return;
                    item.pressed=item.hit(point)>=0;
                    item.pointer=args.Pointer().PointerId();
                    item.down=point.X;
                    ++item.gesture;
                    return;
                }
                if (!item.pressed || item.pointer!=args.Pointer().PointerId()) return;
                if (mode==1) {
                    if (!item.dragging && std::abs(point.X-item.down)<4) return;
                    item.dragging=true;
                    auto hit=item.hit(point);
                    auto w=hit<0 ? item.width.value:item.options[hit].ActualWidth();
                    item.width={w,0};
                    item.left={std::clamp(point.X-w/2,2.,std::max(2.,item.bar.ActualWidth()-2-w)),0};
                    self->drawTab(group);
                    return;
                }
                // Some Button templates drop capture just before raising
                // PointerReleased. Only cancel an interrupted contact.
                if (mode==4 && !args.Pointer().IsInContact()) {
                    item.bar.DispatcherQueue().TryEnqueue([weak,group,gesture=item.gesture] {
                        if (auto owner=weak.get();owner && owner->tabs_) {
                            auto& row=owner->tabs_->segments[group];
                            if (row.pressed && row.gesture==gesture) {
                                row.dragging=row.pressed=false;
                                owner->drawTab(group);
                            }
                        }
                    });
                    return;
                }
                const bool moved=item.dragging;
                item.pressed=item.dragging=false;
                if (!moved) return;
                int index=mode==2 ? item.hit(point):-1;
                if (index<0) self->drawTab(group);
                else self->commitTab(group,index);
            }),true);
        };
        observe(UIElement::PointerPressedEvent(),0);
        observe(UIElement::PointerMovedEvent(),1);
        observe(UIElement::PointerReleasedEvent(),2);
        observe(UIElement::PointerCanceledEvent(),3);
        observe(UIElement::PointerCaptureLostEvent(),4);
    };
    Activated([weak](auto&&,auto&& args) {
        if (args.WindowActivationState()!=WindowActivationState::Deactivated) return;
        if (auto self=weak.get(); self && self->tabs_) {
            for (size_t i=0;i<self->tabs_->segments.size();++i) {
                auto& segment=self->tabs_->segments[i];
                if (!segment.pressed && !segment.dragging) continue;
                segment.pressed=segment.dragging=false;
                self->drawTab(i,true);
            }
        }
    });
    bind(0,FeedStrip(),FeedStripLens(),{RecentFeed(),SeriesFeed()});
    bind(1,SearchModes(),SearchModesLens(),{FindBooks(),FindAuthors(),FindNarrators(),FindLocal()});
    bind(2,SortStrip(),SortStripLens(),{ByRelevance(),ByTitle(),ByRecent()});
    bind(3,AlbumTabs(),AlbumTabsLens(),{ChapterTab(),SynopsisTab()});
    bind(4,RoomTabs(),RoomTabsLens(),{RoomTextTab(),RoomChapterTab()});
    bind(5,ProgressModes(),ProgressLens(),{AnyProgress(),NotStarted(),InProgress(),CompletedBooks()});
}

void MainWindow::refreshTabs() {
    if (!tabs_) return;
    auto style=desk::style(glassLayout() ? L"SegmentTab":L"ShelfChoice");
    for (size_t i=0;i<tabs_->segments.size();++i) {
        auto& item=tabs_->segments[i];
        for (auto const& option:item.options) option.Style(style);
        item.pressed=item.dragging=false;
        if (!usesGlass()) {
            if (glassLayout()) item.bar.Background(desk::color(item.bar.ActualTheme()==ElementTheme::Dark ? 0x23303A:0xF0F4F6));
            else item.bar.Background(nullptr);
        }
        drawTab(i,true);
    }
}

void MainWindow::commitTab(size_t group,int index) {
    if (!tabs_) return;
    auto& item=tabs_->segments[group];
    if (index<0 || static_cast<size_t>(index)>=item.options.size()) return;
    if (busy_ || demo_ || item.selected==index || (group==0 && !ReloadButton().IsEnabled())) {
        selectTab(group,item.selected);
        return;
    }
    if (composing_ && (group==1 || group==2 || group==5)) {
        selectTab(group,item.selected);
        return;
    }
    if (group==5) {
        if (ProgressModes().Visibility()!=Visibility::Visible) return;
        if (currentSection()==AUD_DOWNLOADS) localFilter_=static_cast<uint32_t>(index);
        else if (currentSection()==AUD_CATALOG && !searchMode_) filters_=static_cast<uint32_t>(index);
        else return;
        selectTab(group,index);
        request(0);
    } else if (group==4) {
        if (!room_ || RoomTabs().Visibility()!=Visibility::Visible) return;
        roomText_=index==0;
        followRoom();
    } else if (group==3) albumPage(index==1);
    else if (group==0) switchFeed(index==1,true);
    else if (group==1 && discovering()) {
        discoverTab_=index;
        searchMode_=index==2 ? 256u:index==3 ? 512u:0u;
        request(0);
    } else if (group==1) {
        constexpr uint32_t scopes[]{0,256,512,3};
        changeSearch(scopes[index],SearchBox().Text(),false);
    } else if (currentSection()==AUD_CATALOG) {
        constexpr uint32_t orders[]{0,4,16};
        selectTab(group,index);
        request(0,false,true,64u|orders[index]);
    }
}

void MainWindow::selectTab(size_t group,int index,bool animate) {
    if (!tabs_) return;
    auto& item=tabs_->segments[group];
    item.selected=index;
    for (size_t i=0;i<item.options.size();++i) item.options[i].IsChecked(static_cast<int>(i)==index);
    drawTab(group,!animate);
}

void MainWindow::drawTab(size_t group,bool layout) {
    if (!tabs_) return;
    auto& item=tabs_->segments[group];
    if (!glassLayout() || compact_ || item.selected<0 || !item.bar.IsLoaded() || item.bar.ActualWidth()<10 ||
        (group==0 && HomeHeading().Visibility()!=Visibility::Visible) ||
        ((group==1 || group==2 || group==5) && CatalogBar().Visibility()!=Visibility::Visible) ||
        (group==2 && OrderBar().Visibility()!=Visibility::Visible) ||
        ((group<3 || group==5) && BrowserView().Visibility()!=Visibility::Visible) ||
        (group==4 && (AlbumView().Visibility()!=Visibility::Visible || !room_)) ||
        (group==3 && (AlbumView().Visibility()!=Visibility::Visible || room_ || AlbumDirectory().Visibility()!=Visibility::Visible)) ||
        item.bar.Visibility()!=Visibility::Visible ||
        item.options[item.selected].Visibility()!=Visibility::Visible) {
        item.lens.Visibility(Visibility::Collapsed);
        item.pressed=item.dragging=item.live=false;
        item.width={};
        return;
    }
    auto const& target=item.options[item.selected];
    if (target.ActualWidth()<1) {
        item.live=false;
        item.width={};
        item.lens.Visibility(Visibility::Collapsed);
        return;
    }
    const double goal=target.TransformToVisual(item.bar).TransformPoint({}).X;
    const bool animate=glassMoves() && !layout && item.width.value>0;
    if (!item.live) item.tick={};
    const auto dt=motion::elapsed(item.tick);
    if (!item.dragging) {
        item.live=item.left.step(goal,dt,animate,AUD_SPRING_NAV);
        item.live|=item.width.step(target.ActualWidth(),dt,animate,AUD_SPRING_NAV);
    } else item.live=false;
    if (item.live && !tabs_->timer.IsRunning()) tabs_->timer.Start();
    const auto stretch=item.dragging ? 2.5:std::min(4.,std::abs(item.left.speed)*0.006);
    const auto x=std::max(0.,item.left.value-stretch);
    const auto width=std::min(item.bar.ActualWidth()-x,item.width.value+2*stretch);
    if (width<1) return;
    item.lens.Visibility(Visibility::Visible);
    Canvas::SetLeft(item.lens,x);
    item.lens.Width(width);
    item.lens.Background(tabBrush(item.bar,x,width));
}
}
