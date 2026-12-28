#include "pch.h"
#include "MainWindow.xaml.h"
#include "GlassMotion.h"
#include "Interface.h"
#include <winrt/Microsoft.UI.Input.h>
#include <array>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using Windows::Foundation::Rect;

namespace {
ScrollViewer scrollOf(DependencyObject const& node) {
    const auto n=Media::VisualTreeHelper::GetChildrenCount(node);
    for (int i=0;i<n;++i) {
        auto child=Media::VisualTreeHelper::GetChild(node,i);
        if (auto scroll=child.try_as<ScrollViewer>()) return scroll;
        if (auto nested=scrollOf(child)) return nested;
    }
    return nullptr;
}

bool same(Rect a,Rect b) {
    return a.X==b.X && a.Y==b.Y && a.Width==b.Width && a.Height==b.Height;
}

struct ItemLight {
    Border view;
    Rect bounds{};
    motion::Spring x,y,alpha;
    bool dirty{true};

    void reset() {
        view.Opacity(0);
        view.Background(nullptr);
        view.Tag(nullptr);
        bounds={};
        x=y=alpha={};
        dirty=true;
    }

    // The visible row is the destination immediately. Only the sampled
    // background lags behind, never the text, hit target or keyboard focus.
    bool move(Rect rect,bool slide,bool animate,double dt) {
        const bool has=rect.Width>0;
        if (has && !same(rect,bounds)) {
            const auto dx=bounds.X-rect.X+x.value;
            const auto dy=bounds.Y-rect.Y+y.value;
            const bool nearItem=slide && animate && rect.Width==bounds.Width && rect.Height==bounds.Height &&
                std::abs(dx)<rect.Width*2.3 && std::abs(dy)<rect.Height*2.3;
            if (nearItem) { x.value=dx; y.value=dy; }
            else x=y={};
            bounds=rect;
            view.Width(rect.Width);
            view.Height(rect.Height);
            view.CenterPoint({rect.Width/2,rect.Height/2,0});
            dirty=true;
        }
        if (!has && bounds.Width<=0) return false;
        bool live=x.step(0,dt,animate,AUD_SPRING_NAV);
        live|=y.step(0,dt,animate,AUD_SPRING_NAV);
        live|=alpha.step(has ? 1:0,dt,animate,has ? AUD_SPRING_LIGHT:AUD_SPRING_LEAVE);
        if (!has && alpha.value<=0.01) { reset(); return false; }
        const auto sx=std::min(5.,std::abs(x.speed)*0.002);
        const auto sy=std::min(4.,std::abs(y.speed)*0.002);
        view.Translation({bounds.X+static_cast<float>(x.value),bounds.Y+static_cast<float>(y.value),0});
        view.Scale({static_cast<float>(1+2*sx/bounds.Width),static_cast<float>(1+2*sy/bounds.Height),1});
        view.Opacity(std::clamp(alpha.value,0.,1.));
        return live;
    }
};

// A single, soft specular light travels with the active cell, never
// requiring a new copy of its cover or text on each mouse move.
Border rowLight(Canvas const& canvas, bool tile) {
    auto falloff=[](double width,double height,uint8_t alpha) {
        Media::RadialGradientBrush brush;
        brush.MappingMode(Media::BrushMappingMode::Absolute);
        brush.RadiusX(width);
        brush.RadiusY(height);
        Media::GradientStop center,edge;
        center.Color({alpha,255,255,255});
        edge.Color({0,255,255,255});
        edge.Offset(1);
        brush.GradientStops().Append(center);
        brush.GradientStops().Append(edge);
        return brush;
    };
    Border light;
    light.Visibility(Visibility::Collapsed);
    light.CornerRadius(tile ? CornerRadius{16,16,16,16}:CornerRadius{15,15,15,15});
    light.BorderThickness({1.4,1.4,1.4,1.4});
    light.Background(falloff(tile ? 115:200,tile ? 105:130,35));
    light.BorderBrush(falloff(tile ? 81:108,tile ? 82:74,235));
    Canvas::SetZIndex(light,2);
    canvas.Children().Append(light);
    return light;
}

struct RowSurface {
    ListViewBase list{nullptr};
    Canvas canvas{nullptr};
    weak_ref<FrameworkElement> pointer;
    weak_ref<ScrollViewer> scroller;
    ItemLight choice,hover;
    Border gleam{nullptr};
    Windows::Foundation::Point goal{},shine{};
    bool needs{},slide{},scrolling{};
    int wait{};
    motion::Clock::time_point last{};

    void clear() {
        choice.reset();
        hover.reset();
        if (gleam) gleam.Visibility(Visibility::Collapsed);
        pointer=weak_ref<FrameworkElement>{};
        last={};
        wait=0;
        needs=slide=scrolling=false;
    }

    Rect locate(FrameworkElement item,bool tiled) const {
        if (!item || !item.IsLoaded()) return {};
        if (tiled) {
            if (auto c=item.try_as<GridViewItem>())
                if (auto content=c.Content().try_as<FrameworkElement>()) item=content;
        }
        if (item.ActualWidth()<10 || item.ActualHeight()<10) return {};
        const auto p=item.TransformToVisual(canvas).TransformPoint({});
        const auto w=static_cast<float>(item.ActualWidth());
        const auto h=static_cast<float>(item.ActualHeight());
        if (p.Y+h<=0 || p.Y>=canvas.ActualHeight() || p.X+w<=0 || p.X>=canvas.ActualWidth()) return {};
        return {p.X,p.Y,w,h};
    }
};
}

struct GlassRows {
    std::array<RowSurface,4> panes;
    Microsoft::UI::Dispatching::DispatcherQueueTimer timer{nullptr};
    void enqueue(size_t index,bool select=false,bool scroll=false) {
        auto& pane=panes[index];
        if (!pane.needs) pane.last={};
        pane.needs=true;
        if (select) { pane.slide=true; pane.wait=0; }
        if (scroll) { pane.slide=false; pane.scrolling=true; pane.pointer=weak_ref<FrameworkElement>{}; }
        if (!timer.IsRunning()) timer.Start();
    }
};

uint8_t MainWindow::coverRank(uint32_t row) {
    if (selectedBook()==static_cast<int>(row)) return 0;
    auto list=grid_ ? BookGrid().as<ListViewBase>():BookList().as<ListViewBase>();
    if (!list.IsLoaded() || row>=list.Items().Size()) return 2;
    auto cell=list.ContainerFromIndex(row).try_as<FrameworkElement>();
    if (!cell || !cell.IsLoaded()) return 2;
    const auto y=cell.TransformToVisual(list).TransformPoint({}).Y;
    return y<list.ActualHeight() && y+cell.ActualHeight()>0 ? 1:2;
}

void MainWindow::prioritizeCovers() {
    if (rows_.empty() || demo_) return;
    {
        std::lock_guard lock{mutex_};
        if (coversPending_.empty()) return;
    }
    // Never inspect XAML from the worker or hold its mutex during layout.
    std::vector<uint8_t> rank;
    for (uint32_t row=0;row<rows_.size();++row) rank.push_back(coverRank(row));
    std::lock_guard lock{mutex_};
    for (auto& job:coversPending_) {
        if (!job.proof && job.operation!="paper" && job.serial==serial_ && job.index<rank.size()) job.coverRank=rank[job.index];
    }
}

// Store a position in the row rather than a pixel offset. The user may
// resize the window or fold the rail while searching a different list.
MainWindow::SearchOrigin MainWindow::originHere() {
    auto selected=selectedBook();
    auto id=selected>=0 && static_cast<size_t>(selected)<rows_.size() ? rows_[selected].id:std::string{};
    SearchOrigin origin{currentSection(),index_,searchMode_,filters_,localFilter_,std::move(id),
                        featured_ ? featured_->id:std::string{},seriesPage_,{},0.};
    auto list=grid_ ? BookGrid().as<ListViewBase>():BookList().as<ListViewBase>();
    if (!list.IsLoaded()) return origin;
    for (uint32_t i=0;i<rows_.size();++i) {
        auto cell=list.ContainerFromIndex(i).try_as<FrameworkElement>();
        if (!cell || !cell.IsLoaded() || cell.ActualHeight()<1) continue;
        auto y=cell.TransformToVisual(list).TransformPoint({}).Y;
        if (y+cell.ActualHeight()<=0 || y>=list.ActualHeight()) continue;
        origin.firstVisible=rows_[i].id;
        origin.clipped=std::clamp(-y/cell.ActualHeight(),0.,1.);
        break;
    }
    return origin;
}

void MainWindow::restoreViewport(SearchOrigin const& spot) {
    if (spot.firstVisible.empty()) return;
    const auto before=std::find_if(rows_.begin(),rows_.end(),[&](auto const& row){ return row.id==spot.firstVisible; });
    if (before==rows_.end()) return;
    const auto index=static_cast<uint32_t>(before-rows_.begin());
    auto list=grid_ ? BookGrid().as<ListViewBase>():BookList().as<ListViewBase>();
    if (index>=list.Items().Size()) return;
    list.ScrollIntoView(list.Items().GetAt(index),ScrollIntoViewAlignment::Leading);
    list.DispatcherQueue().TryEnqueue([weak=get_weak(),grid=grid_,index,serial=serial_,spot] {
        auto self=weak.get();
        if (!self || self->serial_!=serial || grid!=self->grid_ || index>=self->rows_.size() ||
            self->rows_[index].id!=spot.firstVisible || self->BrowserView().Visibility()!=Visibility::Visible) return;
        auto list=grid ? self->BookGrid().as<ListViewBase>():self->BookList().as<ListViewBase>();
        if (!list.IsLoaded()) return;
        list.UpdateLayout();
        auto cell=list.ContainerFromIndex(index).try_as<FrameworkElement>();
        auto scroll=scrollOf(list);
        if (!cell || !cell.IsLoaded() || !scroll || cell.ActualHeight()<1) return;
        auto y=cell.TransformToVisual(scroll).TransformPoint({}).Y;
        auto top=std::clamp(scroll.VerticalOffset()+y+spot.clipped*cell.ActualHeight(),0.,scroll.ScrollableHeight());
        if (std::abs(scroll.VerticalOffset()-top)>0.65)
            scroll.ChangeView(nullptr,box_value(top).as<Windows::Foundation::IReference<double>>(),nullptr,true);
        self->prioritizeCovers();
    });
}

void MainWindow::setupGlassRows() {
    glassRows_=std::make_shared<GlassRows>();
    auto& rows=*glassRows_;
    auto weak=get_weak();
    rows.timer=Root().DispatcherQueue().CreateTimer();
    rows.timer.Interval(std::chrono::milliseconds(16));
    rows.timer.Tick([weak](auto&& timer,auto&&) {
        if (auto self=weak.get();self && self->glassRows_) self->stepGlassRows();
        else timer.Stop();
    });
    auto bind=[&](size_t index,ListViewBase const& list,Canvas const& canvas) {
        auto& pane=rows.panes[index];
        pane.list=list;
        pane.canvas=canvas;
        canvas.Children().Append(pane.hover.view);
        canvas.Children().Append(pane.choice.view);
        pane.clear();
        auto update=[weak,index](bool selection=false,bool scroll=false) {
            if (auto self=weak.get();self && self->glassRows_ && self->usesGlass())
                self->glassRows_->enqueue(index,selection,scroll);
        };
        list.SelectionChanged([update](auto&&,auto&&){update(true);});
        list.Loaded([update](auto&&,auto&&){update();});
        list.Unloaded([weak,index](auto&&,auto&&) {
            if (auto self=weak.get();self && self->glassRows_) self->glassRows_->panes[index].clear();
        });
        list.SizeChanged([update](auto&&,auto&&){update(false,true);});
        list.RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),[update](auto&&,auto&&){update(false,true);});
        list.RegisterPropertyChangedCallback(ItemsControl::ItemsSourceProperty(),[weak,index,update](auto&&,auto&&) {
            if (auto self=weak.get();self && self->glassRows_) self->glassRows_->panes[index].clear();
            update();
        });
        list.PointerExited([weak,index,update](auto&&,auto&&) {
            if (auto self=weak.get();self && self->glassRows_) {
                self->glassRows_->panes[index].pointer=weak_ref<FrameworkElement>{};
                update();
            }
        });
        list.AddHandler(UIElement::PointerMovedEvent(),box_value(Input::PointerEventHandler(
            [weak,index,update](auto&&,auto&& args) {
                auto self=weak.get();
                if (!self || !self->glassRows_ || !self->usesGlass()) return;
                auto& state=self->glassRows_->panes[index];
                auto node=args.OriginalSource().template try_as<DependencyObject>();
                FrameworkElement hit{nullptr};
                while (node && node!=state.list) {
                    if (node.template try_as<Primitives::SelectorItem>()) {
                        hit=node.template as<FrameworkElement>();
                        break;
                    }
                    node=Media::VisualTreeHelper::GetParent(node);
                }
                if (hit && state.gleam && self->glassMoves())
                    state.goal=args.GetCurrentPoint(state.canvas).Position();
                else if (hit==state.pointer.get()) return;
                state.pointer=hit ? winrt::make_weak(hit):weak_ref<FrameworkElement>{};
                update();
            })),true);
    };
    rows.panes[0].gleam=rowLight(BookRowGlass(),false);
    rows.panes[1].gleam=rowLight(GridRowGlass(),true);
    bind(0,BookList(),BookRowGlass());
    bind(1,BookGrid(),GridRowGlass());
    rows.panes[2].gleam=ChapterGlint();
    bind(2,Chapters(),ChapterRowGlass());
    bind(3,CaptionLines(),CaptionRowGlass());
}

// The synthetic native preview can have a pointer and selection on
// different books. Never inject system input or activate playback here.
void MainWindow::previewCoverHover(bool active) {
    if (!downloadSmoke_ || !glassRows_ || !grid_ || actions_.size()<3) return;
    auto& item=actions_[2];
    item.hover=active;
    revealPlay(2);
    positionCover(item.mount,active);
    auto cell=BookGrid().ContainerFromIndex(2).try_as<FrameworkElement>();
    glassRows_->panes[1].pointer=active && cell ? winrt::make_weak(cell):weak_ref<FrameworkElement>{};
    glassRows_->enqueue(1);
    if (active) {
        const auto stack=item.mount.Child().as<Grid>();
        if (stack.Children().Size())
            reflectAt(stack.Children().GetAt(0).as<FrameworkElement>(),{24,104},false,false);
    } else clearReflection();
}

void MainWindow::previewChapterHover(bool active) {
    if (!offlineSmoke_ || !glassRows_ || chapterLabels_.size()!=2) return;
    auto& pane=glassRows_->panes[2];
    const auto index=Chapters().SelectedIndex()==0 ? 1:0;
    auto cell=Chapters().ContainerFromIndex(index).try_as<FrameworkElement>();
    if (!cell) return;
    chapterHover(index,active);
    const auto area=pane.locate(cell,false);
    pane.pointer=active ? winrt::make_weak(cell):weak_ref<FrameworkElement>{};
    pane.goal={area.X+area.Width*0.68f,area.Y+area.Height*0.28f};
    glassRows_->enqueue(2);
}

void MainWindow::refreshGlassRows(bool reset) {
    if (!glassRows_) return;
    auto& rows=*glassRows_;
    if (reset) {
        rows.timer.Stop();
        // Retain the default item presenters for keyboard navigation,
        // automation, focus and accessible solid or high contrast modes.
        auto ink=[&](wchar_t const* key,double opacity=1) {
            if (auto brush=Root().Resources().Lookup(box_value(hstring(key))).try_as<Media::Brush>())
                brush.Opacity(usesGlass() ? 0:opacity);
        };
        for (auto key:{L"ListViewItemBackgroundSelected",L"ListViewItemBackgroundSelectedPointerOver",
                       L"GridViewItemBackgroundSelected",L"GridViewItemBackgroundSelectedPointerOver",
                       L"GridViewItemSelectedBorderBrush",L"GridViewItemSelectedPointerOverBorderBrush",
                       L"GridViewItemSelectedPressedBorderBrush",L"GridViewItemSelectedInnerBorderBrush"})
            ink(key);
        ink(L"ListViewItemBackgroundPointerOver",0.48);
        ink(L"GridViewItemBackgroundPointerOver",0.48);
        ink(L"GridViewItemPointerOverBorderBrush",0.48);
    }
    for (size_t i=0;i<rows.panes.size();++i) {
        auto& pane=rows.panes[i];
        if (reset) pane.clear();
        if (!usesGlass()) continue;
        pane.choice.dirty=pane.hover.dirty=true;
        rows.enqueue(i);
    }
}

void MainWindow::stepGlassRows() {
    auto& rows=*glassRows_;
    bool more=false;
    for (size_t i=0;i<rows.panes.size();++i) {
        auto& pane=rows.panes[i];
        if (!pane.needs) continue;
        const auto& list=pane.list;
        const auto& canvas=pane.canvas;
        if (!usesGlass() || !list.IsLoaded() || list.Visibility()!=Visibility::Visible ||
            !canvas.IsLoaded() || canvas.ActualWidth()<1 || canvas.ActualHeight()<1) {
            pane.clear();
            continue;
        }
        try {
            if (!pane.scroller.get()) {
                if (auto scroller=scrollOf(list)) {
                    pane.scroller=winrt::make_weak(scroller);
                    scroller.ViewChanged([weak=get_weak(),i](auto&& sender,auto&& e) {
                        if (auto self=weak.get();self && self->glassRows_ && self->usesGlass() &&
                            self->glassRows_->panes[i].scroller.get()==sender) {
                            if (i<2 && !e.IsIntermediate()) self->prioritizeCovers();
                            self->clearReflection(self->glassRows_->panes[i].list);
                            self->glassRows_->enqueue(i,false,true);
                        }
                    });
                }
            }
            const Rect area{0,0,static_cast<float>(canvas.ActualWidth()),static_cast<float>(canvas.ActualHeight())};
            if (!canvas.Clip() || !same(canvas.Clip().Rect(),area)) {
                Media::RectangleGeometry clip;
                clip.Rect(area);
                canvas.Clip(clip);
            }
            const auto index=list.SelectedIndex();
            auto element=index>=0 ? list.ContainerFromIndex(index).try_as<FrameworkElement>():nullptr;
            const Rect selected=pane.locate(element,i==1);
            const auto pointer=pane.pointer.get();
            const Rect hover=pointer==element ? Rect{}:pane.locate(pointer,i==1);
            const bool animate=glassMoves() && !pane.scrolling;
            const auto dt=motion::elapsed(pane.last);
            pane.needs=pane.choice.move(selected,pane.slide,animate,dt);
            pane.needs|=pane.hover.move(hover,pane.gleam!=nullptr,animate,dt);
            // One small light rides the sampled row, whichever of the two
            // surfaces owns it. Pointer motion never re-renders the lens.
            if (auto gleam=pane.gleam) {
                auto& light=pointer==element ? pane.choice:pane.hover;
                if (!animate || !pointer || (pointer==element ? selected: hover).Width<=8 ||
                    light.bounds.Width<=8 || light.bounds.Height<=8) {
                    gleam.Visibility(Visibility::Collapsed);
                } else {
                    if (gleam.Visibility()!=Visibility::Visible) {
                        pane.shine=pane.goal;
                        gleam.Visibility(Visibility::Visible);
                    }
                    const auto k=static_cast<float>(1-std::exp(-33*dt));
                    pane.shine.X+=(pane.goal.X-pane.shine.X)*k;
                    pane.shine.Y+=(pane.goal.Y-pane.shine.Y)*k;
                    pane.needs|=std::hypot(pane.goal.X-pane.shine.X,pane.goal.Y-pane.shine.Y)>0.15f;
                    const auto x=light.bounds.X+static_cast<float>(light.x.value)+2;
                    const auto y=light.bounds.Y+static_cast<float>(light.y.value)+2;
                    gleam.Translation({x,y,0});
                    gleam.Width(light.bounds.Width-4);
                    gleam.Height(light.bounds.Height-4);
                    gleam.Opacity(std::clamp(light.alpha.value,0.,1.));
                    for (auto const& fill:{gleam.Background(),gleam.BorderBrush()}) {
                        if (auto brush=fill.try_as<Media::RadialGradientBrush>()) {
                            brush.Center({pane.shine.X-x,pane.shine.Y-y});
                            brush.GradientOrigin(brush.Center());
                        }
                    }
                }
            }
            if (index>=0 && !element && pane.wait++<3) pane.needs=true;
            for (auto light:{&pane.choice,&pane.hover}) {
                if (light->dirty && light->bounds.Width>0) {
                    light->dirty=false;
                    paintRow(light->view,i>=2,light==&pane.hover,light->bounds);
                }
            }
            pane.slide=pane.scrolling=false;
            more|=pane.needs;
        } catch (hresult_error const&) {
            // A virtualized item may leave the visual tree between events.
            pane.clear();
        }
    }
    if (!more) rows.timer.Stop();
}
}
