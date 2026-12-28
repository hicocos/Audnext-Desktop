#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include "GlassMotion.h"
#include <dwmapi.h>
#include <microsoft.ui.xaml.window.h>
#include <winrt/Microsoft.UI.Input.h>
#include <winrt/Windows.UI.ViewManagement.h>
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>
#include <array>
#include <cstring>
#include <cmath>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace std::chrono_literals;
namespace {
using Scene = std::shared_ptr<AudGlassScene>;
using Pixels = std::shared_ptr<AudImage>;
using Media::Brush;
using Media::ImageBrush;
using Timer = Microsoft::UI::Dispatching::DispatcherQueueTimer;
using Windows::Foundation::Point;

enum Role : uint32_t { control, rail, player, sheet, loginForm, selection, primary, inverse, albumCard,
                       thumb, field, readout, jacket, reading, transportGroup, playKey, keyLight, selectedItem, hoveredItem, sleeve, pearl, toolTray, chosenPreset, coverHighlight,
                       albumLight, roomLight, coverKey, previewLine, crossing, soundLight, miniature, accessory, settingsRail, settingsCard, category, sampleLens, browseTrack, finderSheet, scopeLens, selectionBar };

struct Layer {
    FrameworkElement target{nullptr};
    AudGlassLens spec{};
    Scene scene;
    Pixels pixels;
    Brush brush{nullptr};
};

void paint(FrameworkElement const& view, Brush const& brush) {
    if (auto border=view.try_as<Border>()) border.Background(brush);
    else if (auto panel=view.try_as<Panel>()) panel.Background(brush);
    else if (auto control=view.try_as<Control>()) control.Background(brush);
}

ImageBrush imageBrush(AudImage const* pixels, uint32_t width, uint32_t height, bool fill=true) {
    if (!pixels || !width || !height) return nullptr;
    Media::Imaging::WriteableBitmap bitmap(static_cast<int32_t>(width),static_cast<int32_t>(height));
    const auto buffer=bitmap.PixelBuffer();
    if (buffer.Length()!=aud_image_size(pixels)) return nullptr;
    std::memcpy(buffer.data(),aud_image_bytes(pixels),buffer.Length());
    bitmap.Invalidate();
    ImageBrush brush;
    brush.ImageSource(bitmap);
    brush.Stretch(fill ? Media::Stretch::Fill : Media::Stretch::UniformToFill);
    return brush;
}

ImageBrush sceneBrush(Scene const& scene, bool fill=true) {
    uint32_t width{},height{};
    auto pixels=aud_glass_pixels(scene.get(),&width,&height);
    return imageBrush(pixels,width,height,fill);
}

struct Plane {
    Scene scene;
    float left{}, top{}, width{}, height{};
};

bool shelfArt(DependencyObject const& node) {
    const auto border=node.try_as<Border>();
    return border && unbox_value_or<hstring>(border.Tag(),hstring{})==L"audnext.cover";
}

bool visible(FrameworkElement const& view) {
    return view && view.IsLoaded() && view.ActualWidth()>1 && view.ActualHeight()>1 &&
        view.Visibility()==Visibility::Visible;
}

AudGlassLens geometry(FrameworkElement const& view, Point origin, Plane const& plane,
                      Role role, float radius, float inset=0) {
    const double w=view.ActualWidth(), h=view.ActualHeight();
    const auto scale=static_cast<float>(std::min({2.0,view.XamlRoot().RasterizationScale(),std::sqrt(630000.0/(w*h))}));
    return {static_cast<uint32_t>(std::round(w*scale)), static_cast<uint32_t>(std::round(h*scale)),scale,
        origin.X-plane.left,origin.Y-plane.top,plane.width,plane.height,radius,inset,role,
        view.ActualTheme()==ElementTheme::Dark ? 1u:0u};
}
}

// The cover keeps a single native image. Move a translucent reflection
// over it, reusing the same texture as the pointer moves. Only the
// material sample refracts the pixels beneath the pointer.
struct CoverLight {
    Border layer{nullptr};
    Media::Imaging::WriteableBitmap bitmap{nullptr};
    AudGlassLens stamp{};
    Scene picture;

    void clear() {
        if (layer) layer.Background(nullptr);
        layer=nullptr;
        bitmap=nullptr;
        stamp={};
        picture.reset();
    }

    void place(Border const& target,Scene const& scene,Point pointer,float level,bool sample=false,float pressure=0) {
        if (!scene || !target || !target.IsLoaded() || level<=0.012f) { clear(); return; }
        const auto canvas=target.Parent().try_as<FrameworkElement>();
        if (!visible(canvas) || !canvas.XamlRoot()) { clear(); return; }
        const auto width=static_cast<float>(canvas.ActualWidth());
        const auto height=static_cast<float>(canvas.ActualHeight());
        uint32_t sw{},sh{};
        if (!aud_glass_pixels(scene.get(),&sw,&sh) || !sw || !sh || width<28) { clear(); return; }
        if (layer!=target || picture!=scene) {
            clear();
            layer=target;
            picture=scene;
        }
        const auto side=sample ? std::min({64.f,height-4,width}):std::clamp(std::round(width*0.90f),42.f,168.f);
        if (sample) {
            if (side<10) { clear(); return; }
            pointer.X=std::clamp(pointer.X,side/2,width-side/2);
            pointer.Y=height/2;
            layer.Opacity(std::clamp(2.*level,0.,1.));
        }
        auto x=std::round(pointer.X-side/2),y=std::round(pointer.Y-side/2);
        auto px=static_cast<uint32_t>(std::round(std::min({side*2.,side*canvas.XamlRoot().RasterizationScale(),210.})));
        const auto zoom=std::max(width/sw,height/sh);
        const auto radius=std::max(1.f,std::round(side*0.5f*std::min(1.f,level)));
        const auto inset=sample ? std::max(3.f,side/2-radius+pressure*3):0.f;
        AudGlassLens spec{px,px,px/side,x+(zoom*sw-width)/2,y+(zoom*sh-height)/2,
            zoom*sw,zoom*sh,radius,inset,sample ? sampleLens:coverHighlight,
            sample && canvas.ActualTheme()==ElementTheme::Dark ? 1u:0u};
        if (!sample) {
            // Surface light depends on radius and size, never on the crop.
            spec.left=spec.top=0;
            if (!layer.RenderTransform().try_as<Media::TranslateTransform>())
                layer.RenderTransform(Media::TranslateTransform{});
            auto offset=layer.RenderTransform().as<Media::TranslateTransform>();
            offset.X(x);
            offset.Y(y);
        }
        if (bitmap && !std::memcmp(&stamp,&spec,sizeof(stamp))) return;
        Pixels patch(aud_glass_render(scene.get(),spec),aud_image_free);
        if (!patch) { clear(); return; }
        if (!bitmap || stamp.width!=px) {
            bitmap=Media::Imaging::WriteableBitmap(px,px);
            ImageBrush brush;
            brush.ImageSource(bitmap);
            brush.Stretch(Media::Stretch::Fill);
            layer.Background(brush);
        }
        auto buffer=bitmap.PixelBuffer();
        if (buffer.Length()!=aud_image_size(patch.get())) { clear(); return; }
        std::memcpy(buffer.data(),aud_image_bytes(patch.get()),buffer.Length());
        bitmap.Invalidate();
        layer.Width(side);
        layer.Height(side);
        if (sample) {
            // Keep the optical patch in XAML space so clipping and window
            // snapshots use the same coordinates as the sampled image.
            auto offset=layer.RenderTransform().as<Media::TranslateTransform>();
            offset.X(x);
            offset.Y(y);
        }
        stamp=spec;
    }
};

struct PlayFace {
    Media::Imaging::WriteableBitmap bitmap{nullptr};
    std::chrono::steady_clock::time_point began{};
    int state{-1};
    float from{}, mix{};
    bool running{};
};

// A single lens below the controls. Changing keys retargets the spring
// even if a pointer crossed the narrow space between two buttons.
struct TransportLight {
    Timer timer{nullptr};
    weak_ref<Border> face;
    motion::Spring horizontal,brightness,pressure,size;
    motion::Clock::time_point last{};
    double center{};
    bool inside{},pressed{},middle{};

    void reset() {
        if (timer) timer.Stop();
        if (auto spot=face.get()) {
            spot.Opacity(0);
            spot.Translation({0,0,0});
            spot.Scale({1,1,1});
        }
        face=weak_ref<Border>{};
        inside=pressed=middle=false;
        horizontal=brightness=pressure=size={};
        last={};
    }

    void start() {
        if (!timer.IsRunning()) {
            last=motion::Clock::now();
            timer.Start();
        }
    }
    void leave() {
        if (inside) {
            inside=pressed=false;
            start();
        }
    }
    void point(Border const& spot,StackPanel const& strip,FrameworkElement const& key,
               Point p,bool down,bool play) {
        if (spot!=face.get()) { reset(); face=winrt::make_weak(spot); }
        double w=key.ActualWidth();
        center=key.TransformToVisual(strip).TransformPoint({static_cast<float>(w/2),0}).X-
            strip.ActualWidth()/2+std::clamp((p.X-w/2)*0.14,-2.4,2.4);
        if (brightness.value<0.02) horizontal={center,0};
        inside=true;
        middle=play;
        if (down && !pressed) pressure.speed=std::max(pressure.speed,12.);
        pressed=down;
        start();
    }
    void step(bool animate) {
        auto spot=face.get();
        if (!animate || !visible(spot)) { reset(); return; }
        const auto dt=motion::elapsed(last);
        bool live=horizontal.step(center,dt,true,AUD_SPRING_NAV);
        live|=brightness.step(inside ? 1.:0.,dt,true,inside ? AUD_SPRING_LIGHT:AUD_SPRING_LEAVE);
        live|=pressure.step(pressed ? 1.:0.,dt,true,pressed ? AUD_SPRING_PRESS:AUD_SPRING_CONTROL);
        live|=size.step(middle ? 1.:0.,dt);
        const auto stretch=std::min(13.,std::abs(horizontal.speed)*0.009);
        const auto length=43+9*size.value;
        spot.CenterPoint({22,22,0});
        spot.Translation({static_cast<float>(horizontal.value),0,0});
        spot.Scale({static_cast<float>((length+stretch+pressure.value*3)/44.),
                    static_cast<float>((length-stretch*0.26-pressure.value*3)/44.),1});
        spot.Opacity(std::clamp(brightness.value,0.,1.));
        if (!inside && brightness.value<0.01) reset();
        else if (!live) timer.Stop();
    }
};

// Animate the actual presenter. The pointer can complete the arrival
// immediately, so a fast second click acts on the final control geometry.
struct SheetMotion {
    Timer clock{nullptr};
    weak_ref<FrameworkElement> view;
    motion::Clock::time_point start{};

    void finish() {
        if (clock) clock.Stop();
        if (auto panel=view.get()) {
            panel.Scale({1,1,1});
            panel.Opacity(1);
        }
        view=weak_ref<FrameworkElement>{};
    }

    void step() {
        auto panel=view.get();
        const auto dt=std::chrono::duration<double>(motion::Clock::now()-start).count();
        if (dt>=0.28 || !visible(panel)) { finish(); return; }
        const auto delta=static_cast<float>(1-aud_glass_step({0,0},1,dt,AUD_SPRING_CONTROL).value);
        panel.Scale({1-0.075f*delta,1-0.105f*delta,1});
        panel.Opacity(std::min(1.,0.60+dt*3.64));
    }

    void unfold(Grid const& surface,FrameworkElement const& anchor,Grid const& root) {
        finish();
        if (!visible(surface) || !visible(anchor)) return;
        try {
            auto panel=surface.as<FrameworkElement>();
            auto node=Media::VisualTreeHelper::GetParent(surface);
            while (node) {
                if (auto presenter=node.try_as<FlyoutPresenter>()) { panel=presenter; break; }
                node=Media::VisualTreeHelper::GetParent(node);
            }
            const auto w=static_cast<float>(panel.ActualWidth()),h=static_cast<float>(panel.ActualHeight());
            if (w<2 || h<2) return;
            const Point mid{static_cast<float>(anchor.ActualWidth()/2),static_cast<float>(anchor.ActualHeight()/2)};
            Point pivot{};
            try {
                pivot=anchor.TransformToVisual(panel).TransformPoint(mid);
            } catch (hresult_error const&) {
                // Some unconstrained flyouts have a separate XamlRoot.
                auto p=anchor.TransformToVisual(root).TransformPoint(mid);
                pivot={w*static_cast<float>(p.X/std::max(1.,root.ActualWidth())),p.Y<root.ActualHeight()/2 ? 0.f:h};
            }
            panel.CenterPoint({std::clamp(pivot.X,0.f,w),std::clamp(pivot.Y,0.f,h),0});
            view=winrt::make_weak(panel);
            start=motion::Clock::now();
            step();
            clock.Start();
        } catch (hresult_error const&) { finish(); }
    }
};

struct GlassState {
    Windows::UI::ViewManagement::UISettings ui{};
    Windows::UI::ViewManagement::AccessibilitySettings accessibility{};
    event_token contrastToken{}, colors{}, advanced{}, animations{};
    Timer redraw{nullptr};
    Timer motion{nullptr};
    Timer selectionTimer{nullptr};
    SheetMotion sheetMotion;
    weak_ref<FrameworkElement> opener;
    Timer playback{nullptr};
    TransportLight keys;
    std::array<PlayFace,2> faces;
    struct {
        Layer patch;
        Timer timer{nullptr}, linger{nullptr};
        motion::Spring amount;
        motion::Clock::time_point last{};
        float anchor{};
        int direction{};
        bool leaving{};
    } readout;
    HWND host{};
    motion::Spring nav;
    double navGoal{};
    motion::Clock::time_point navTick{},lightTick{};
    Button selected{nullptr};
    bool enabled{}, clear{}, moving{}, started{}, closed{}, preview{}, contrast{};
    COLORREF caption=DWMWA_COLOR_DEFAULT;
    ElementTheme theme=ElementTheme::Default;
    ElementTheme playerTheme=ElementTheme::Default;
    Media::SolidColorBrush paper(bool dark) const {
        if (contrast) return Media::SolidColorBrush(ui.UIElementColor(Windows::UI::ViewManagement::UIElementType::Window));
        return desk::color(dark ? 0x151C22:0xFFFFFF);
    }
    uint64_t revision{}, popup{}, rowImage{}, finderLoad{};
    std::array<Scene,4> sources;
    std::array<std::optional<ImageBrush>,12> prints;
    Media::Imaging::WriteableBitmap findBitmap{nullptr};
    AudGlassLens findSpec{};
    AudFinderLight findLight{};
    std::weak_ptr<AudGlassScene> findScene;
    std::array<Brush,4> wallpapers{nullptr,nullptr,nullptr,nullptr};
    std::vector<Layer> layers;
    std::vector<Layer> priorControls;
    uint32_t presentedMode{3},priorMode{3};
    CoverLight glint;
    Media::Imaging::WriteableBitmap band{nullptr};
    Scene cover,albumPlane,alternatePlane;
    Brush alternateBrush{nullptr};
    uint32_t alternateMode{};
    std::array<Brush,7> badges{nullptr,nullptr,nullptr,nullptr,nullptr,nullptr,nullptr};
    Plane sheetSource;
    uint64_t settingsRevision{},sheetLoad{};
    Timer categoryTimer{nullptr};
    motion::Spring category;
    double categoryGoal{};
    bool categoryChosen{};
    motion::Clock::time_point categoryTick{};
    Scene presetSurface;
    weak_ref<FrameworkElement> presetHost;
    Scene dockCover,dockPlane;
    std::string dockKey;
    uint32_t dockMode{};
    Brush dockBrush{nullptr};
    Scene featureCover,banner;
    Scene materialExample;
    uint32_t exampleTone{};
    Brush bannerBrush{nullptr};
    uint64_t featureVersion{};
    float ratio{};
    uint32_t bannerTheme{};
    Brush albumBrush{nullptr};
    Media::Animation::Storyboard colour{nullptr};
    uint32_t albumMode{};
    Grid lightHost{nullptr};
    Border highlight{nullptr};
    Media::TranslateTransform lightOffset{nullptr};
    FrameworkElement lit{nullptr};
    event_token litUnloaded{};
    Point pointer{}, goal{};
    motion::Spring brightness,press;
    double pressure{};
    float direction{};
    bool outside{};
};

bool MainWindow::glassMoves() const {
    return glassLayout() && glass_->moving;
}

void MainWindow::setupGlass() {
    glass_=std::make_shared<GlassState>();
    auto& g=*glass_;
    wchar_t enabled[2]{};
    g.preview=(downloadSmoke_ || offlineSmoke_) && GetEnvironmentVariableW(L"AUDNEXT_TEST_RENDER",nullptr,0)>1 &&
        GetEnvironmentVariableW(L"AUDNEXT_SMOKE_PORT",nullptr,0)>1 &&
        GetEnvironmentVariableW(L"AUDNEXT_TEST_TRANSPARENCY",enabled,2)==1 && enabled[0]==L'1';
    auto ui=Root().DispatcherQueue();
    const auto weak=get_weak();
    g.categoryTimer=ui.CreateTimer();
    g.categoryTimer.Interval(16ms);
    g.categoryTimer.Tick([weak](auto&& timer,auto&&) {
        if (auto self=weak.get(); self && self->glassLayout()) self->animateCategoryLens();
        else timer.Stop();
    });
    g.redraw=ui.CreateTimer();
    g.redraw.IsRepeating(false);
    g.redraw.Interval(30ms);
    g.redraw.Tick([weak](auto&&,auto&&) {
        if (auto self=weak.get(); self && self->glassLayout()) {
            self->updateGlassFrame();
            self->refreshTracks();
            if (self->usesGlass()) self->drawGlass();
            else self->moveGlassSelection(false);
        }
    });
    auto changed=[weak,ui](auto&&,auto&&) {
        ui.TryEnqueue([weak] {
            if (auto self=weak.get()) self->updateMaterial();
        });
    };
    // Desktop systems can expose display settings without supporting
    // subscriptions from an unpackaged window. Recheck on activation too.
    try {
        g.contrastToken=g.accessibility.HighContrastChanged(changed);
    } catch (hresult_error const&) {
        // AccessibilitySettings::HighContrastChanged can report
        // ERROR_NOT_FOUND outside a packaged app. Use system colours.
        try { g.colors=g.ui.ColorValuesChanged(changed); } catch (hresult_error const&) {}
    }
    try { g.advanced=g.ui.AdvancedEffectsEnabledChanged(changed); } catch (hresult_error const&) {}
    if (g.ui.try_as<Windows::UI::ViewManagement::IUISettings6>()) {
        try { g.animations=g.ui.AnimationsEnabledChanged(changed); } catch (hresult_error const&) {}
    }
    Root().ActualThemeChanged(changed);
    AlbumView().ActualThemeChanged(changed);
    auto layout=[weak](auto&&,auto&&) { if (auto self=weak.get()) self->queueGlass(); };
    for (FrameworkElement const& view: std::vector<FrameworkElement>{
        Root(), LoginView(), LoginPlate(), BrowserView(), Sidebar(), FindWell(), FindPalette(), ProgressModes(), PlaySelected(), LocalOptions(), HomeShortcuts(), ContinuePanel(),
        AlbumView(), AlbumToolPlate(), AlbumHeader(), NotesGlass(), DownloadPlate(), ManageDownloads(), DownloadButton(), CoverFrame(), RoomFrame(), CoverKey(), RoomKey(), DeckPlate(), TransportBar(), DockWindow(), RoomField()}) {
        view.Loaded(layout);
        view.SizeChanged(layout);
        view.RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),[weak](auto&&,auto&&) {
            if (auto self=weak.get()) {
                self->clearReflection();
                self->queueGlass();
            }
        });
    }
    NowCover().RegisterPropertyChangedCallback(UIElement::OpacityProperty(),[weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->NowGlass().Opacity(self->NowCover().Opacity());
    });
    TransportBar().RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),[weak](auto&&,auto&&) {
        if (auto self=weak.get(); self && self->glassLayout() && !self->usesGlass())
            self->SolidPlayer().Visibility(self->TransportBar().Visibility());
    });
    AlbumHeader().RegisterPropertyChangedCallback(UIElement::OpacityProperty(),[weak](auto&&,auto&&) {
        if (auto self=weak.get()) {
            self->AlbumGlass().Opacity(self->AlbumHeader().Opacity());
            self->AlbumMount().Opacity(self->AlbumHeader().Opacity());
            if (self->AlbumHeader().Opacity()>0) self->queueGlass();
        }
    });
    Root().SizeChanged([weak](auto&&,auto&&) {
        if (auto self=weak.get(); self && self->usesGlass() &&
            self->LibraryOverlay().Visibility()==Visibility::Visible)
            self->glassPopup(self->LibraryPlate(),true);
    });
    LibraryOverlay().RegisterPropertyChangedCallback(UIElement::VisibilityProperty(),[weak](auto&&,auto&&) {
        if (auto self=weak.get()) {
            self->clearReflection();
            if (self->LibraryOverlay().Visibility()==Visibility::Visible) self->glassPopup(self->LibraryPlate());
            else {
                ++self->glass_->sheetLoad;
                ++self->glass_->settingsRevision;
                self->glass_->sheetSource={};
                self->glass_->categoryTimer.Stop();
                self->glass_->categoryChosen=false;
                self->CategoryLens().Visibility(Visibility::Collapsed);
                self->CategoryLens().Background(nullptr);
                self->CategoryTray().Background(nullptr);
                self->LibraryClose().ClearValue(Control::BackgroundProperty());
                self->LibraryPlate().Background(self->glass_->paper(self->Root().ActualTheme()==ElementTheme::Dark));
            }
        }
    });
    // Unconstrained flyouts have a separate input tree. Observe each
    // tree without consuming events, and keep the highlight in its own
    // coordinates. A button never has to surrender capture or focus.
    auto follow=[weak](Grid const& host) {
        for (auto const& [event,mode]:std::vector<std::pair<RoutedEvent,int>>{
            {UIElement::PointerMovedEvent(),0}, {UIElement::PointerPressedEvent(),1},
            {UIElement::PointerReleasedEvent(),2}, {UIElement::PointerCanceledEvent(),3}}) {
            host.AddHandler(event,box_value<Input::PointerEventHandler>([weak,mode](auto&& sender,auto&& args) {
                if (auto self=weak.get();self && sender==self->glass_->lightHost) self->glassPointer(args,mode);
            }),true);
        }
        host.PointerExited([weak](auto&& sender,auto&&) {
            if (auto self=weak.get();self && sender==self->glass_->lightHost) self->clearReflection();
        });
    };
    g.sheetMotion.clock=ui.CreateTimer();
    g.sheetMotion.clock.Interval(16ms);
    g.sheetMotion.clock.Tick([weak](auto&& sender,auto&&) {
        if (auto self=weak.get(); self && self->glassMoves()) self->glass_->sheetMotion.step();
        else sender.Stop();
    });
    g.lightHost=Root();
    g.highlight=Reflection();
    g.lightOffset=LightOffset();
    follow(Root());
    for (auto const& [flyout,panel]:std::vector<std::pair<Flyout,StackPanel>>{
        {SleepOptions(),SleepContent()},{SkipOptions(),SkipContent()},{RateOptions(),RateContent()},{JumpOptions(),JumpContent()},
        {SoundOptions(),SoundContent()},{VolumeOptions(),VolumeContent()},{RepeatOptions(),RepeatContent()},{NowDirectory(),DirectoryPanel()},
        {MiniTools(),MiniToolsContent()}}) {
        Grid host;
        Border glow;
        Media::TranslateTransform offset;
        glow.RenderTransform(offset);
        glow.IsHitTestVisible(false);
        glow.HorizontalAlignment(HorizontalAlignment::Left);
        glow.VerticalAlignment(VerticalAlignment::Top);
        glow.Visibility(Visibility::Collapsed);
        glow.Background(LightFill());
        glow.BorderBrush(LightEdge());
        glow.BorderThickness({1.2,1.2,1.2,1.2});
        // Keep the original scroll host. The glow stays above the
        // viewport, while the frosted backdrop follows its content.
        auto content=flyout.Content();
        flyout.Content(nullptr);
        host.Children().Append(content);
        host.Children().Append(glow);
        flyout.Content(host);
        follow(host);
        auto target=winrt::make_weak(panel);
        auto surface=winrt::make_weak(host);
        if (auto scroll=content.try_as<ScrollViewer>()) {
            scroll.ViewChanged([weak,surface](auto&&,auto&&) {
                if (auto self=weak.get(); self && self->glass_->lightHost==surface.get()) self->clearReflection();
            });
        }
        flyout.Opened([weak,target,surface,glow,offset](auto&& sender,auto&&) {
            if (auto self=weak.get()) {
                self->clearReflection();
                auto& state=*self->glass_;
                state.lightHost=surface.get();
                state.highlight=glow;
                state.lightOffset=offset;
                auto opener=sender.template as<Flyout>().Target();
                if (self->glassMoves() && opener) {
                    state.opener=winrt::make_weak(opener);
                    state.sheetMotion.unfold(surface.get(),opener,self->Root());
                } else state.opener=weak_ref<FrameworkElement>{};
                if (auto view=target.get()) self->glassPopup(view);
            }
        });
        flyout.Closed([weak,target,surface](auto&&,auto&&) {
            if (auto self=weak.get()) {
                auto& state=*self->glass_;
                if (state.lightHost==surface.get()) {
                    ++state.popup;
                    state.presetSurface.reset();
                    state.presetHost=weak_ref<FrameworkElement>{};
                    self->RateHighlight().Background(nullptr);
                    self->SleepModeRing().Background(nullptr);
                    self->SoundRing().Background(nullptr);
                    self->IntroRing().Background(nullptr);
                    self->OutroRing().Background(nullptr);
                    self->JumpModeRing().Background(nullptr);
                    self->JumpPointRing().Background(nullptr);
                    state.sheetMotion.finish();
                    self->clearReflection();
                    state.lightHost=self->Root();
                    state.highlight=self->Reflection();
                    state.lightOffset=self->LightOffset();
                    auto anchor=state.opener.get();
                    state.opener=weak_ref<FrameworkElement>{};
                    if (self->glassMoves() && self->usesGlass() && visible(anchor)) {
                        const Point center{static_cast<float>(anchor.ActualWidth()/2),static_cast<float>(anchor.ActualHeight()/2)};
                        self->reflectAt(anchor,center,false,true);
                        state.brightness.value=0.86;
                        state.press.speed=9;
                    }
                }
                if (auto view=target.get()) paint(view,state.paper(view.ActualTheme()==ElementTheme::Dark));
            }
        });
    }
    auto choose=[weak](auto&& sender,auto&&) {
        auto self=weak.get();
        if (!self) return;
        auto item=sender.template as<ToggleMenuFlyoutItem>();
        uint32_t mask=AUD_MATERIAL_CLASSIC;
        bool enabled=item==self->UseClassic();
        if (item==self->ReduceTransparency() || item==self->ReduceMotion()) {
            enabled=item.IsChecked();
            mask=item==self->ReduceTransparency() ? AUD_MATERIAL_OPAQUE : AUD_MATERIAL_STILL;
        }
        if (!aud_material_set(mask,enabled ? mask : 0))
            self->LoginStatus().Text(L"无法保存界面材质，请检查本机存储权限。");
        self->updateMaterial();
    };
    for (auto const& item : {UseLiquid(),UseClassic(),ReduceTransparency(),ReduceMotion()}) item.Click(choose);

    Activated([weak](auto&&,auto&& args) {
        if (auto self=weak.get()) {
            if (args.WindowActivationState()==WindowActivationState::Deactivated) {
                self->clearReflection();
                self->finishFine(false);
                if (self->turn_.held) self->finishTurn();
            }
            else self->updateMaterial();
        }
    });
    setupReadingScale();
    setupTracks();
    setupGlassRows();
    g.keys.timer=ui.CreateTimer();
    g.keys.timer.Interval(16ms);
    g.keys.timer.Tick([weak](auto&& sender,auto&&) {
        if (auto self=weak.get()) self->glass_->keys.step(self->usesGlass() && self->glassMoves());
        else sender.Stop();
    });
    setupCounters();
    setupPresets();
    setupTabs();
    bindSwitch(RateSeparate(),RateSeparateFace());
    bindSwitch(SoundFast(),SoundFastFace());
    bindSwitch(PlayerNight(),PlayerNightFace());
    bindSwitch(FinishChapter(),FinishFace());
    g.readout.timer=ui.CreateTimer();
    g.readout.timer.Interval(16ms);
    g.readout.timer.Tick([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->tickReadout();
    });
    g.readout.linger=ui.CreateTimer();
    g.readout.linger.Interval(780ms);
    g.readout.linger.IsRepeating(false);
    g.readout.linger.Tick([weak](auto&&,auto&&) {
        if (auto self=weak.get();self && (self->showingSkip_ || self->showingRate_)) self->hideReadout(true);
    });
    if (auto native=get_strong().try_as<::IWindowNative>()) native->get_WindowHandle(&g.host);
    g.playback=ui.CreateTimer();
    g.playback.Interval(16ms);
    g.playback.Tick([weak](auto&&,auto&&) {
        if (auto self=weak.get()) {
            auto& state=*self->glass_;
            if (state.faces[0].running) self->tickPlaybackIcon(false);
            if (state.faces[1].running) self->tickPlaybackIcon(true);
            if (!state.faces[0].running && !state.faces[1].running) state.playback.Stop();
        }
    });
    g.selectionTimer=ui.CreateTimer();
    g.selectionTimer.Interval(16ms);
    g.selectionTimer.Tick([weak](auto&&,auto&&) {
        if (auto self=weak.get()) self->paintGlassSelection();
    });
    g.motion=ui.CreateTimer();
    g.motion.Interval(16ms);
    g.motion.Tick([weak](auto&&,auto&&) {
        auto self=weak.get();
        if (!self) return;
        auto& state=*self->glass_;
        try {
            const auto view=state.lit;
            if (!view || !state.moving || !visible(view)) { self->clearReflection(); return; }
            const auto dt=motion::elapsed(state.lightTick);
            const bool glowing=state.brightness.step(state.outside ? 0.:1.,dt,true,AUD_SPRING_LIGHT);
            const auto curve=state.pressure ? AUD_SPRING_PRESS:AUD_SPRING_CONTROL;
            const bool pressing=state.press.step(state.pressure,dt,true,curve);
            const auto origin=view.TransformToVisual(state.lightHost).TransformPoint({});
            auto w=static_cast<float>(view.ActualWidth()), h=static_cast<float>(view.ActualHeight());
            const auto reach=static_cast<float>(1-std::exp(-33*dt));
            state.pointer.X+=(state.goal.X-state.pointer.X)*reach;
            state.pointer.Y+=(state.goal.Y-state.pointer.Y)*reach;
            const auto light=static_cast<float>(state.brightness.value);
            if (view==self->CoverFrame()) state.glint.place(self->CoverSpot(),state.cover,state.pointer,light);
            else if (view==self->RoomFrame()) state.glint.place(self->RoomSpot(),state.cover,state.pointer,light);
            else if (view==self->NowFrame()) state.glint.place(self->NowSpot(),state.dockCover,state.pointer,light);
            else if (view==self->materialSample_.get()) {
                if (auto lens=self->sampleLight_.get()) {
                    const auto tone=view.ActualTheme()==ElementTheme::Dark ? 8u:7u;
                    if (state.exampleTone!=tone || !state.materialExample) {
                        state.exampleTone=tone;
                        state.materialExample=Scene(aud_glass_scene(tone,nullptr,0,0,0),aud_glass_free);
                    }
                    auto canvas=lens.Parent().as<Grid>();
                    const auto p=view.TransformToVisual(canvas).TransformPoint(state.pointer);
                    state.glint.place(lens,state.materialExample,p,light,true,static_cast<float>(state.press.value));
                }
            }
            else if (view==self->ContinueCoverFrame()) {
                auto p=state.pointer;
                p.X-=1;
                p.Y-=1;
                if (state.featureVersion==self->featureVersion_)
                    state.glint.place(self->BannerSpot(),state.featureCover,p,light);
                else state.glint.clear();
            } else if (shelfArt(view)) {
                auto it=std::find_if(self->actions_.begin(),self->actions_.end(),
                    [&](auto const& action) { return action.picture==view; });
                if (it!=self->actions_.end()) state.glint.place(it->spot,it->artwork,state.pointer,light);
            }
            const auto amount=static_cast<float>(state.brightness.value*0.85-state.press.value*2.5);
            view.CenterPoint({w/2,h/2,0});
            const bool artwork=view==self->CoverFrame() || view==self->RoomFrame() || view==self->NowFrame() ||
                view==self->ContinueCoverFrame() || shelfArt(view);
            if (!artwork && view!=self->ContinuePanel())
                view.Scale({1+amount/std::max(46.f,w),1+amount/std::max(48.f,h),1});
            if (state.direction) view.Translation({state.direction*static_cast<float>(state.press.value)*2.4f,0,0});
            state.lightOffset.X(origin.X);
            state.lightOffset.Y(origin.Y);
            state.highlight.Width(w);
            state.highlight.Height(h);
            const auto r=view==self->ContinuePanel() ? 18.:view==self->ContinueCoverFrame() ? 9.:
                view==self->CoverFrame() ? 11.:view==self->RoomFrame() ? 16.:
                (view==self->NowFrame() || shelfArt(view)) ? 8.:std::min<double>(h/2,22);
            state.highlight.CornerRadius({r,r,r,r});
            for (auto const& brush : {self->LightFill(),self->LightEdge()}) {
                brush.Center({state.pointer.X,state.pointer.Y});
                brush.GradientOrigin({state.pointer.X,state.pointer.Y});
            }
            state.highlight.Opacity(std::clamp(state.brightness.value,0.0,1.0));
            state.highlight.Visibility(Visibility::Visible);
            if (!glowing && !pressing &&
                std::hypot(state.goal.X-state.pointer.X,state.goal.Y-state.pointer.Y)<0.15) {
                state.motion.Stop();
                if (state.outside) self->clearReflection();
            }
        } catch (hresult_error const&) { self->clearReflection(); }
    });
    updateMaterial();
}

void MainWindow::closeGlass() {
    if (!glass_) return;
    auto& g=*glass_;
    g.closed=true;
    if (g.colour) g.colour.Stop();
    g.sheetMotion.finish();
    stopCoverMove();
    resetRoomMotion();
    refreshSwitches();
    refreshTracks(true);
    tracks_.reset();
    presets_.reset();
    counters_.reset();
    tabs_.reset();
    g.playback.Stop();
    g.keys.reset();
    refreshGlassRows(true);
    glassRows_.reset();
    g.readout.timer.Stop();
    g.readout.linger.Stop();
    g.readout.patch={};
    g.selectionTimer.Stop();
    g.categoryTimer.Stop();
    g.sheetSource={};
    ++g.settingsRevision;
    g.redraw.Stop();
    clearReflection();
    ++g.popup;
    ++g.sheetLoad;
    ++g.revision;
    if (g.contrastToken.value) g.accessibility.HighContrastChanged(g.contrastToken);
    if (g.colors.value) g.ui.ColorValuesChanged(g.colors);
    if (g.advanced.value) g.ui.AdvancedEffectsEnabledChanged(g.advanced);
    if (g.animations.value) g.ui.AnimationsEnabledChanged(g.animations);
    g.layers.clear();
    g.dockCover.reset();
    g.dockPlane.reset();
    g.dockBrush=nullptr;
    g.dockKey.clear();
    g.sources={};
    g.cover.reset();
    g.albumPlane.reset();
    g.albumBrush=nullptr;
    g.alternatePlane.reset();
    g.alternateBrush=nullptr;
    g.priorControls.clear();
    g.featureCover.reset();
    g.banner.reset();
    g.bannerBrush=nullptr;
}

void MainWindow::discardTransportGlass() {
    if (!glass_ || glass_->closed) return;
    auto& g=*glass_;
    ++g.revision;
    if (g.lit==NowFrame()) clearReflection();
    g.dockCover.reset();
    g.dockPlane.reset();
    g.dockKey.clear();
    g.dockBrush=nullptr;
    NowGlass().Background(nullptr);
    MiniAura().Background(nullptr);
    MiniReflection().OpacityTransition(nullptr);
    MiniReflection().Opacity(0);
    MiniReflection().Background(nullptr);
    MiniRim().OpacityTransition(nullptr);
    MiniRim().Opacity(0);
    for (auto const& button:{NowSpeed(),NowSkip(),NowEffects(),NowTimer()})
        button.ClearValue(Control::BackgroundProperty());
    DockWindow().Background(nullptr);
    if (usesGlass()) {
        if (compact_) PaperScene().Background(g.wallpapers[Root().ActualTheme()==ElementTheme::Dark ? 1:0]);
        TransportBar().Background(desk::color(0,0));
        DockTransportLens().Background(nullptr);
        DockKeyLight().Background(nullptr);
        NowToggle().ClearValue(Control::BackgroundProperty());
    }
    std::erase_if(g.layers,[this](auto const& layer) {
        return layer.target==NowSpeed() || layer.target==NowSkip() || layer.target==NowEffects() ||
            layer.target==NowTimer() || layer.target==MiniAura() || layer.target==MiniReflection() ||
            layer.target==NowGlass() || layer.target==TransportBar() || layer.target==DockTransportLens() ||
            layer.target==DockKeyLight() || layer.target==NowToggle() || layer.target==DockWindow();
    });
}

// The first layout must be legible while the artwork and optical
// surfaces are still on the worker. Never reuse the previous book's tint.
void MainWindow::prepareAlbumGlass() {
    if (!usesGlass()) return;
    auto& g=*glass_;
    const bool dark=room_ || AlbumView().ActualTheme()==ElementTheme::Dark;
    auto wallpaper=g.wallpapers[dark ? 1:0];
    if (wallpaper) AlbumView().Background(wallpaper);
    else AlbumView().Background(desk::color(dark ? 0x102332:0xDCEFF4));
    for (auto const& panel:{AlbumGlass(),DeckPlate(),AlbumToolPlate()}) {
        panel.CornerRadius({24,24,24,24});
        panel.Background(desk::color(dark ? 0x132532:0xFFFFFF,dark ? 185:126));
    }
    ChapterQuery().Background(desk::color(dark ? 0x162C3A:0xFFFFFF,171));
    // Theme resources switch immediately. Never leave the old dark
    // transport under freshly dark glyphs while waiting for worker pixels.
    AlbumTransportLens().Background(nullptr);
    AlbumKeyLight().Background(nullptr);
    for (auto const& button:{FocusButton(),ReadAlong(),ToggleAudio(),ManageDownloads(),DownloadButton()})
        button.ClearValue(Control::BackgroundProperty());
    const auto mode=room_ ? 2u:dark ? 1u:0u;
    auto field=g.albumMode==mode ? g.albumBrush:g.alternateMode==mode ? g.alternateBrush:Brush{nullptr};
    AlbumColour().Background(field);
    RoomField().Opacity(room_ && field ? 0.:1.);
    if (mode!=g.presentedMode && mode!=g.priorMode) return;
    const auto& previous=mode==g.presentedMode ? g.layers:g.priorControls;
    for (auto const& item:previous) {
        const auto view=item.target;
        if (view!=FocusButton() && view!=AlbumTransportLens() && view!=DeckPlate() &&
            view!=AlbumToolPlate() && view!=AlbumGlass() && view!=ToggleAudio() &&
            view!=ChapterQuery() && view!=AlbumTabs() && view!=ReadAlong() && view!=RoomTabs() &&
            view!=RoomArrows() && view!=NotesGlass() && view!=DownloadPlate() && view!=ManageDownloads() && view!=DownloadButton()) continue;
        const auto& spec=item.spec;
        if (item.brush && spec.scale>0 && (spec.dark!=0)==dark &&
            std::abs(view.ActualWidth()*spec.scale-spec.width)<1. &&
            std::abs(view.ActualHeight()*spec.scale-spec.height)<1.)
            paint(view,item.brush);
    }
}

void MainWindow::discardAlbumGlass() {
    if (!glass_) return;
    stopCoverMove();
    auto& g=*glass_;
    if (g.lit==CoverFrame() || g.lit==RoomFrame()) clearReflection();
    ++g.revision;
    if (g.colour) g.colour.Stop();
    g.colour=nullptr;
    AlbumColour().Background(nullptr);
    for (auto const& button:{ReadAlong(),FocusButton(),ToggleAudio(),CoverKey(),RoomKey(),ManageDownloads(),DownloadButton()})
        button.ClearValue(Control::BackgroundProperty());
    ChapterQuery().ClearValue(Control::BackgroundProperty());
    g.cover.reset();
    g.albumPlane.reset();
    g.albumBrush=nullptr;
    g.alternatePlane.reset();
    g.alternateBrush=nullptr;
    g.priorControls.clear();
    g.presentedMode=g.priorMode=3;
    // A window can change albums without a resize. Clear optical pixels
    // immediately, even while the next cover is still being decoded.
    CoverGlass().Background(nullptr);
    AlbumTabs().Background(nullptr);
    NotesGlass().Background(nullptr);
    for (auto const& response:{AlbumReflection(),RoomReflection()}) {
        response.OpacityTransition(nullptr);
        response.Opacity(0);
        response.Background(nullptr);
    }
    AlbumAura().Background(nullptr);
    RoomAura().Background(nullptr);
    RoomTabs().Background(nullptr);
    RoomArrows().Background(nullptr);
    RoomLocate().ClearValue(Control::BackgroundProperty());
    AlbumTransportLens().Background(nullptr);
    AlbumKeyLight().Background(nullptr);
    g.keys.reset();
    refreshGlassRows(true);
    RoomGlass().Background(nullptr);
    RoomMarker().Background(desk::color(0x143D45));
    RoomField().Opacity(1);
    if (usesGlass()) {
        AlbumView().Background(nullptr);
        AlbumGlass().Background(nullptr);
        DeckPlate().Background(nullptr);
        AlbumToolPlate().Background(nullptr);
    }
    std::erase_if(g.layers,[this](auto const& layer) {
        if (layer.target==NowGlass() || layer.target==MiniAura() || layer.target==MiniReflection()) return false;
        return layer.spec.role==jacket || layer.spec.role==reading || layer.spec.role==previewLine ||
               layer.target==RoomTabs() || layer.target==RoomArrows() || layer.target==RoomLocate() ||
               layer.spec.role==albumLight || layer.spec.role==roomLight || layer.spec.role==soundLight || layer.spec.role==coverKey ||
               layer.target==AlbumGlass() || layer.target==AlbumToolPlate() ||
               layer.target==DeckPlate() || layer.target==AlbumTransportLens() || layer.target==AlbumKeyLight() ||
               layer.target==ChapterQuery() || layer.target==ReadAlong() || layer.target==AlbumTabs() ||
               layer.target==NotesGlass() || layer.target==DownloadPlate() || layer.target==ManageDownloads() || layer.target==DownloadButton() ||
               layer.target==FocusButton() || layer.target==ToggleAudio();
    });
}

bool MainWindow::glassLayout() const {
    return glass_ && glass_->enabled && !glass_->closed;
}

bool MainWindow::usesGlass() const {
    return glass_ && glass_->clear && !glass_->closed;
}

// Keep the native frame for snap layouts, system menus and dragging. The
// compositor ignores unsupported attributes on older versions of Windows.
void MainWindow::updateGlassFrame() {
    if (!glass_ || glass_->closed) return;
    auto& state=*glass_;
    const bool login=LoginView().Visibility()==Visibility::Visible;
    const bool album=!compact_ && AlbumView().Visibility()==Visibility::Visible;
    const bool focus=album && room_;
    const bool dark=login || focus || (album ? AlbumView().ActualTheme():Root().ActualTheme())==ElementTheme::Dark;
    const bool tint=state.enabled && (!login || state.clear);
    const COLORREF color=!tint ? DWMWA_COLOR_DEFAULT :
        login ? RGB(44,80,96) : focus ? RGB(27,53,75) :
        state.clear ? (dark ? RGB(18,45,69):RGB(199,232,242)) :
                      (dark ? RGB(11,21,31):RGB(235,243,246));
    if (color==state.caption) return;
    auto native=get_strong().try_as<::IWindowNative>();
    HWND window{};
    if (!native || FAILED(native->get_WindowHandle(&window)) || !window) return;
    state.caption=color;
    const BOOL immersive=tint && dark;
    const COLORREF text=!tint ? DWMWA_COLOR_DEFAULT : dark ? RGB(242,250,255):RGB(20,46,61);
    DwmSetWindowAttribute(window,DWMWA_USE_IMMERSIVE_DARK_MODE,&immersive,sizeof(immersive));
    DwmSetWindowAttribute(window,DWMWA_CAPTION_COLOR,&color,sizeof(color));
    DwmSetWindowAttribute(window,DWMWA_TEXT_COLOR,&text,sizeof(text));
}

// The two strips share one small bitmap for the lifetime of the window.
// Their positions follow the same spring as the real text.
void MainWindow::lightRoomRim(AudGlassRim pose,double height) {
    if (!usesGlass() || !glassMoves() || pose.opacity<=0.01 || height<=45) {
        RoomRim().Visibility(Visibility::Collapsed);
        return;
    }
    if (!RoomRimTop().Background()) {
        Pixels pixels(aud_glass_reading_rim(),aud_image_free);
        auto brush=imageBrush(pixels.get(),384,36);
        if (!brush) return;
        RoomRimTop().Background(brush);
        RoomRimBottom().Background(brush);
        RoomRimBottom().Scale({-1,-1,1});
    }
    const auto width=RoomViewport().ActualWidth();
    RoomRimTop().Width(pose.width);
    RoomRimBottom().Width(pose.width);
    RoomRimTop().Translation({static_cast<float>(pose.x),0,0});
    RoomRimBottom().CenterPoint({static_cast<float>(pose.width/2),9,0});
    RoomRimBottom().Translation({static_cast<float>(width-pose.x-pose.width),static_cast<float>(height-18),0});
    RoomRim().Opacity(pose.opacity);
    RoomRim().Visibility(Visibility::Visible);
}

// The strip coordinates follow the same span as the active slider. The
// UI compositor moves the two cached images, including during fine seek.
void MainWindow::lightMiniRim() {
    const bool visible=compact_ && usesGlass() && glassMoves() && activePlayer() &&
        TransportBar().Visibility()==Visibility::Visible && (!glass_->host || !IsIconic(glass_->host));
    const bool preview=visible && (previewBar_ || (scrubbingBar_ && scrub_ && scrub_.IsRunning())) && scrubCurrent(true);
    const bool live=visible && miniLights_ && audio_.state==2 && !volume_.muted && volume_.percent && !volume_.disconnected;
    const auto opacity=preview ? 0.96:live ? 0.77*aud_glass_light_level(levels_):0.;
    const double w=visible ? TransportBar().ActualWidth():0.;
    const double h=visible ? TransportBar().ActualHeight():0.;
    auto band=MiniRim();
    if (opacity<0.01 || w<=226 || h<=52) {
        if (band.OpacityTransition()) band.OpacityTransition(nullptr);
        if (band.Opacity()!=0) band.Opacity(0);
        return;
    }
    auto top=MiniRimTop(),bottom=MiniRimBottom();
    if (!top.Background()) {
        Pixels pixels(aud_glass_reading_rim(),aud_image_free);
        auto brush=imageBrush(pixels.get(),384,36);
        if (!brush) return;
        top.Background(brush);
        bottom.Background(brush);
        bottom.CenterPoint({88,8,0});
        bottom.Scale({-1,-1,1});
    }
    const auto span=seekSpan(true);
    const auto value=preview ? scrubAt_:audio_.position;
    const auto fraction=std::clamp(static_cast<double>(value-span.start)/std::max(int64_t{1},span.end-span.start),0.,1.);
    const auto left=25+(w-226)*fraction;
    for (auto const& strip:{top,bottom}) {
        const auto x=static_cast<float>(strip==top ? left:w-176-left);
        const auto y=static_cast<float>(strip==top ? 6:h-22);
        const auto previous=strip.Translation();
        if (previous.y==y && std::abs(previous.x-x)<=0.18f) continue;
        if (band.Opacity()>0 && previous.y==y) {
            Vector3Transition shift;
            shift.Duration(preview ? 115ms:320ms);
            strip.TranslationTransition(shift);
        } else strip.TranslationTransition(nullptr);
        strip.Translation({x,y,0});
    }
    if (std::abs(band.Opacity()-opacity)>0.008) {
        ScalarTransition fade;
        fade.Duration(opacity>band.Opacity() ? 170ms:380ms);
        band.OpacityTransition(fade);
        band.Opacity(opacity);
    }
}

// The travelling cover keeps the decoded print. Only a narrow strip of
// refracted rays changes, in a bounded bitmap shared by the flight frames.
void MainWindow::showCoverBand(double phase,AudGlassScene const* surface) {
    if (!glass_) return;
    auto& g=*glass_;
    auto source=surface ? surface:g.cover.get();
    if (phase<=0 || phase>=1 || !source || !usesGlass() || !glassMoves()) {
        if (g.band) FlyingBand().Background(nullptr);
        g.band=nullptr;
        return;
    }
    try {
        const auto width=std::clamp(std::round(FlyingCover().Width()),48.,280.);
        const auto height=std::clamp(std::round(width*FlyingCover().Height()/FlyingCover().Width()),48.,360.);
        const auto w=static_cast<int>(width),h=static_cast<int>(height);
        AudGlassLens spec{static_cast<uint32_t>(w),static_cast<uint32_t>(h),1,0,0,0,0,0,
            static_cast<float>(phase),crossing,0};
        Pixels patch(aud_glass_render(source,spec),aud_image_free);
        if (!patch) return;
        if (!g.band || g.band.PixelWidth()!=w || g.band.PixelHeight()!=h) {
            g.band=Media::Imaging::WriteableBitmap(w,h);
            ImageBrush brush;
            brush.ImageSource(g.band);
            brush.Stretch(Media::Stretch::Fill);
            FlyingBand().Background(brush);
        }
        auto buffer=g.band.PixelBuffer();
        if (buffer.Length()!=aud_image_size(patch.get())) return;
        std::memcpy(buffer.data(),aud_image_bytes(patch.get()),buffer.Length());
        g.band.Invalidate();
    } catch (hresult_error const&) {
        g.band=nullptr;
        FlyingBand().Background(nullptr);
    }
}

// Keep one small foreground bitmap per disc. Layout, the frosted base and
// the hit target never change when playback is acknowledged.
void MainWindow::playbackIcon(bool dock,int state) {
    if (!glass_ || glass_->closed) return;
    auto& face=glass_->faces[dock];
    if (face.state==state) {
        if (state==1 && glass_->moving && !face.running) tickPlaybackIcon(dock);
        return;
    }
    const bool animate=face.state>=0 && state>=0 && glass_->moving;
    face.from=face.mix;
    face.began=std::chrono::steady_clock::now() - (animate ? 0ms:480ms);
    face.state=state;
    tickPlaybackIcon(dock);
    if (dock) refreshShelfDisc();
}

void MainWindow::tickPlaybackIcon(bool dock) {
    auto& g=*glass_;
    auto& face=g.faces[dock];
    auto image=dock ? NowPlayMotion():AlbumPlayMotion();
    auto symbol=dock ? NowToggleGlyph():AlbumPlayGlyph();
    auto fallback=[&] {
        face.running=false;
        image.Visibility(Visibility::Collapsed);
        symbol.Visibility(Visibility::Visible);
        if (!dock) {
            for (auto const& key:{CoverKeyMotion(),RoomKeyMotion()}) key.Visibility(Visibility::Collapsed);
            for (auto const& icon:{CoverKeyGlyph(),RoomKeyGlyph()}) icon.Visibility(Visibility::Visible);
        }
    };
    if (!glassLayout() || face.state<0) { fallback(); return; }
    try {
        auto elapsed=std::chrono::duration_cast<std::chrono::milliseconds>(
            std::chrono::steady_clock::now()-face.began).count();
        bool shown=dock ? TransportBar().Visibility()==Visibility::Visible :
                          !compact_ && AlbumView().Visibility()==Visibility::Visible;
        face.running=g.moving && shown && (!g.host || !IsIconic(g.host)) && (elapsed<480 || face.state==1);
        const auto ms=face.running ? static_cast<int32_t>(std::min<int64_t>(elapsed,2'000'000'000)):-1;
        Pixels pixels(aud_glass_play(face.state,face.from,ms,&face.mix),aud_image_free);
        if (!pixels) { fallback(); return; }
        if (!face.bitmap) {
            face.bitmap=Media::Imaging::WriteableBitmap(96,96);
            image.Source(face.bitmap);
            if (!dock) {
                CoverKeyMotion().Source(face.bitmap);
                RoomKeyMotion().Source(face.bitmap);
            }
        }
        auto buffer=face.bitmap.PixelBuffer();
        if (aud_image_size(pixels.get())!=buffer.Length()) { fallback(); return; }
        std::memcpy(buffer.data(),aud_image_bytes(pixels.get()),buffer.Length());
        face.bitmap.Invalidate();
        image.Visibility(Visibility::Visible);
        symbol.Visibility(Visibility::Collapsed);
        if (!dock) {
            for (auto const& key:{CoverKeyMotion(),RoomKeyMotion()}) key.Visibility(Visibility::Visible);
            for (auto const& icon:{CoverKeyGlyph(),RoomKeyGlyph()}) icon.Visibility(Visibility::Collapsed);
        }
        if (face.running && !g.playback.IsRunning()) g.playback.Start();
    } catch (hresult_error const&) { fallback(); }
}

// Read the completed output windows from the transport's existing reply.
// Native scale transitions do the interpolation without a UI polling timer.
void MainWindow::showLevels(bool dock,int state) {
    const auto host=dock ? NowLevels():PlayerLevels();
    const auto line=host.Parent().try_as<FrameworkElement>();
    const double threshold=dock ? (compact_ && singleLine_ ? 132.:119.):150.;
    const bool enough=!line || line.ActualWidth()==0 || line.ActualWidth()>=threshold;
    const bool sound=!dock || !compact_ || miniLights_;
    const bool shown=usesGlass() && glassMoves() && state>=1 && state<=3 && enough && sound;
    host.Visibility(shown ? Visibility::Visible:Visibility::Collapsed);
    const bool live=state==2 && !volume_.muted && volume_.percent && !volume_.disconnected;
    const auto value=live ? levels_:0;
    const bool minimized=glass_ && glass_->host && IsIconic(glass_->host);
    const bool lit=sound && value && usesGlass() && glassMoves() && !minimized &&
        (dock ? compact_ && TransportBar().Visibility()==Visibility::Visible :
                follows_ && !compact_ && AlbumView().Visibility()==Visibility::Visible);
    const auto energy=lit ? aud_glass_light_level(value):0.;
    auto reflect=[&](Border const& lamp,bool match) {
        if (!match || !lit) {
            if (lamp.OpacityTransition()) lamp.OpacityTransition(nullptr);
            if (lamp.Opacity()!=0) lamp.Opacity(0);
        } else if (std::abs(lamp.Opacity()-energy)>0.008) {
            ScalarTransition fade;
            fade.Duration(energy>lamp.Opacity() ? 210ms:420ms);
            lamp.OpacityTransition(fade);
            lamp.Opacity(energy);
        }
    };
    if (dock) {
        reflect(MiniReflection(),compact_);
        lightMiniRim();
    } else {
        reflect(AlbumReflection(),!room_ && AlbumHeader().Opacity()>0);
        reflect(RoomReflection(),room_);
    }
    if (!shown || minimized) return;
    const auto dark=host.ActualTheme()==ElementTheme::Dark;
    const auto children=host.Children();
    if (!children.Size() || unbox_value_or<bool>(host.Tag(),!dark)!=dark) {
        children.Clear();
        host.Tag(box_value(dark));
        const auto ink=desk::color(dark ? 0x86E6CC:0x067669);
        for (int i=0;i<8;++i) {
            Border bar;
            bar.Width(2.25);
            bar.Height(17);
            bar.CornerRadius({1.125,1.125,1.125,1.125});
            bar.Background(ink);
            bar.CenterPoint({1.125f,8.5f,0});
            bar.Scale({1,2.25f/17,1});
            children.Append(bar);
        }
    }
    for (uint32_t i=0;i<8;++i) {
        const auto bar=children.GetAt(i);
        const auto level=static_cast<float>((value>>(8*(7-i)))&255)/255;
        const float height=2.25f+level*(14.5f-std::abs(static_cast<float>(i)-3.5f)*1.55f);
        if (live && !bar.ScaleTransition()) {
            Vector3Transition tween;
            tween.Duration(170ms);
            bar.ScaleTransition(tween);
        } else if (!live && bar.ScaleTransition()) bar.ScaleTransition(nullptr);
        if (bar.Scale().y!=height/17) bar.Scale({1,height/17,1});
    }
}

void MainWindow::positionCover(Border const& cover, bool hover) {
    if (!usesGlass()) {
        cover.TranslationTransition(nullptr);
        cover.Translation({0,0,0});
        cover.Shadow(nullptr);
        return;
    }
    if (!cover.Shadow()) cover.Shadow(Media::ThemeShadow{});
    if (glass_->moving && !cover.TranslationTransition()) {
        Vector3Transition transition;
        transition.Duration(160ms);
        cover.TranslationTransition(transition);
    }
    if (!glass_->moving) cover.TranslationTransition(nullptr);
    const bool lifted=hover && glass_->moving;
    cover.Translation({0,0,lifted ? 14.f:9.f});
}

void MainWindow::queueGlass() {
    if (!glassLayout()) return;
    ++glass_->revision;
    glass_->redraw.Start();
}

void MainWindow::clearReflection(DependencyObject const& scope) {
    if (!glass_) return;
    auto& g=*glass_;
    if (scope) {
        DependencyObject node=g.lit;
        while (node && node!=scope) node=Media::VisualTreeHelper::GetParent(node);
        if (!node) return;
    }
    g.keys.leave();
    g.glint.clear();
    if (g.motion) g.motion.Stop();
    if (g.lit) {
        if (g.litUnloaded.value) g.lit.Unloaded(g.litUnloaded);
        g.litUnloaded={};
        g.lit.Scale({1,1,1});
        if (g.direction) g.lit.Translation({0,0,0});
        if (g.lit==CoverFrame()) positionCover(CoverFrame(),false);
    }
    g.lit=nullptr;
    g.press={};
    g.brightness={};
    g.pressure=g.direction=0;
    g.lightTick={};
    if (g.highlight) g.highlight.Visibility(Visibility::Collapsed);
}

void MainWindow::glassPointer(Input::PointerRoutedEventArgs const& args, int mode) {
    if (room_) wakeRoom();
    if (!glassMoves()) return;
    auto& g=*glass_;
    try {
        if (mode==1 && g.sheetMotion.clock.IsRunning()) g.sheetMotion.finish();
        if (!usesGlass()) return;
        if (mode==3) { clearReflection(); return; }
        auto node=args.OriginalSource().try_as<DependencyObject>();
        FrameworkElement view{nullptr};
        while (node && node!=g.lightHost) {
            if (node==CoverFrame() || node==RoomFrame() || node==NowFrame() ||
                node==ContinuePanel() || node==ContinueCoverFrame() || shelfArt(node)) {
                view=node.as<FrameworkElement>();
                break;
            }
            if (auto button=node.try_as<Primitives::ButtonBase>()) {
                if (button.IsEnabled()) view=button;
                break;
            }
            node=Media::VisualTreeHelper::GetParent(node);
        }
        if (!visible(view)) {
            g.keys.leave();
            if (g.lit && !g.outside) {
                g.outside=true;
                g.pressure=0;
                if (!g.motion.IsRunning()) {
                    g.lightTick=motion::Clock::now();
                    g.motion.Start();
                }
            }
            return;
        }
        auto point=args.GetCurrentPoint(view);
        const auto pos=point.Position();
        if (pos.X<0 || pos.Y<0 || pos.X>view.ActualWidth() || pos.Y>view.ActualHeight()) {
            clearReflection(); return;
        }
        reflectAt(view,pos,mode==1 || (mode==0 && point.IsInContact()),
                  mode==2 && point.PointerDeviceType()!=Microsoft::UI::Input::PointerDeviceType::Mouse);
    } catch (hresult_error const&) { clearReflection(); }
}

void MainWindow::reflectAt(FrameworkElement const& view,Point pos,bool pressed,bool leave) {
    if (!usesGlass() || !glass_->moving || !visible(view)) return;
    auto& g=*glass_;
    if (view!=g.lit) {
        clearReflection();
        g.lit=view;
        g.litUnloaded=view.Unloaded([weak=get_weak()](auto&&,auto&&) {
            if (auto self=weak.get()) self->clearReflection();
        });
        g.pointer=pos;
        if (view==NowRewind() || view==RewindAudio() || view==NowPrevious() || view==PreviousChapter()) g.direction=-1;
        if (view==NowForward() || view==ForwardAudio() || view==NowNext() || view==NextChapter()) g.direction=1;
        if (view==CoverFrame()) positionCover(CoverFrame(),true);
        const auto width=view.ActualWidth(), height=view.ActualHeight();
        const auto reach=std::clamp(width*0.61,40.,185.);
        LightFill().RadiusX(reach);
        LightFill().RadiusY(reach);
        LightEdge().RadiusX(std::min(reach,1.45*height));
        LightEdge().RadiusY(std::min(reach,1.45*height));
        const bool dark=view.ActualTheme()==ElementTheme::Dark || view==NowToggle() || view==ToggleAudio() ||
            view==RoomFrame() || view==CoverFrame() || view==NowFrame() || view==ContinuePanel() ||
            view==ContinueCoverFrame() || shelfArt(view);
        LightFill().GradientStops().GetAt(0).Color({static_cast<uint8_t>(dark ? 31:61),255,255,255});
    }
    g.goal=pos;
    g.outside=leave;
    if (!leave && (g.direction || view==ToggleAudio() || view==NowToggle())) {
        const bool dock=view==NowToggle() || view==NowRewind() || view==NowForward() ||
            view==NowNext() || view==NowPrevious();
        g.keys.point(dock ? DockKeyLight():AlbumKeyLight(),dock ? TransportActions():PlaybackButtons(),
                     view,pos,pressed,!g.direction);
    } else g.keys.leave();
    // An impulse keeps very short clicks tactile even when release and
    // press are delivered before the next compositor frame.
    if (pressed && !g.pressure) g.press.speed=std::max(12.,g.press.speed);
    g.pressure=pressed ? 1:0;
    if (!g.motion.IsRunning()) {
        g.lightTick=motion::Clock::now();
        g.motion.Start();
    }
}

void MainWindow::updateMaterial() {
    if (!glass_ || glass_->closed) return;
    auto& g=*glass_;
    const auto flags=aud_material_flags();
    const bool classic=(flags&AUD_MATERIAL_CLASSIC)!=0;
    const bool contrast=g.accessibility.HighContrast();
    const bool enabled=!classic && !contrast;
    const bool clear=enabled && !(flags&AUD_MATERIAL_OPAQUE) && (g.preview || g.ui.AdvancedEffectsEnabled());
    const bool solid=enabled && !clear;
    const bool motion=enabled && !(flags&AUD_MATERIAL_STILL) && (g.preview || g.ui.AnimationsEnabled());
    UseLiquid().IsChecked(!classic);
    UseClassic().IsChecked(classic);
    ReduceTransparency().IsChecked((flags&AUD_MATERIAL_OPAQUE)!=0);
    ReduceMotion().IsChecked((flags&AUD_MATERIAL_STILL)!=0);
    const auto toggles=classic ? Visibility::Collapsed:Visibility::Visible;
    MaterialRule().Visibility(toggles);
    ReduceTransparency().Visibility(toggles);
    ReduceMotion().Visibility(toggles);
    const bool change=g.enabled!=enabled || g.clear!=clear || g.moving!=motion || g.contrast!=contrast ||
        g.theme!=Root().ActualTheme() || g.playerTheme!=AlbumView().ActualTheme();
    const bool contrastChanged=catalogContrast_!=contrast;
    catalogContrast_=contrast;
    if (change || !matchText_ || contrast) {
        using Windows::UI::ViewManagement::UIElementType;
        const bool dark=Root().ActualTheme()==ElementTheme::Dark;
        auto setInk=[&](Media::SolidColorBrush& brush,UIElementType system,uint32_t value) {
            const auto color=contrast ? g.ui.UIElementColor(system):desk::color(value).Color();
            if (brush) brush.Color(color);
            else brush=Media::SolidColorBrush(color);
        };
        setInk(matchFill_,UIElementType::Highlight,dark ? 0x704B12:0xFFE49A);
        setInk(matchText_,UIElementType::HighlightText,dark ? 0xFFF4D5:0x503004);
        setInk(saveInk_,UIElementType::WindowText,dark ? 0xBED0DC:0x3F5663);
        setInk(savedInk_,UIElementType::WindowText,dark ? 0xFF91AA:0xBF2856);
    }
    g.theme=Root().ActualTheme();
    g.playerTheme=AlbumView().ActualTheme();
    g.contrast=contrast;
    g.enabled=enabled;
    g.moving=motion;
    if (change) {
        g.clear=clear;
        g.keys.reset();
        refreshGlassRows(true);
        for (bool dock:{false,true}) {
            auto& face=g.faces[dock];
            face.running=motion && face.state==1;
            face.began=std::chrono::steady_clock::now()-480ms;
            if (face.state>=0) tickPlaybackIcon(dock);
        }
        refreshShelfDisc();
        showLevels(false,follows_ ? audio_.state:0);
        showLevels(true,activePlayer() ? audio_.state:0);
        for (size_t i=0;i<actions_.size();++i) {
            auto& item=actions_[i];
            if (grid_ && contrastChanged && item.saveBook) reflectFavorite(i,false);
            if (grid_ && item.mount) positionCover(item.mount,item.hover);
            if (!item.edge) continue;
            item.edge.Tag(nullptr);
            item.edge.Background(nullptr);
            item.artwork.reset();
            item.play.ClearValue(Control::BackgroundProperty());
            if (item.secondary) item.secondary.Background(desk::color(0x102E3B));
            if (item.badge) item.badge.Background(desk::color(0x102E3B));
            revealPlay(i);
            if (clear) paintSleeve(i);
        }
        if (showingSkip_ || showingRate_ || (!previewAlbum_ && !previewBar_ && !fine_.held &&
            (!scrub_ || !scrub_.IsRunning()))) hideReadout();
        else realignReadout();
        positionCover(CoverFrame(),false);
        positionCover(RoomFrame(),false);
        refreshTracks(true);
        refreshSwitches();
        showSkipChoices(true);
        if (SkipOptions().IsOpen()) guideSkip();
        updateCounter(true,static_cast<uint32_t>(RateSlider().Value()),false);
        updateCounter(false,static_cast<uint32_t>(VolumeLevel().Value()),false);
        if (readingScale_.host) previewReadingScale(readingScale_.draft,false);
        if (room_) sizeRoom();
    }
    if (!motion) {
        revealSettingsPage(false,false,false);
        g.sheetMotion.finish();
        if (g.colour) g.colour.Stop();
        finishTurn();
    }
    if (!motion || !clear) clearReflection();
    if (g.started && !change) { queueGlass(); return; }
    g.started=true;
    g.clear=clear;
    for (auto const& flyout:{SleepOptions(),SkipOptions(),RateOptions(),SoundOptions(),VolumeOptions(),RepeatOptions(),NowDirectory(),MiniTools()})
        flyout.AreOpenCloseAnimationsEnabled(!enabled && !(flags&AUD_MATERIAL_STILL));
    updateGlassFrame();
    moveGlassSelection(false);
    ++g.revision;
    ++g.popup;
    ++g.sheetLoad;
    const auto dark=Root().ActualTheme()==ElementTheme::Dark;
    const auto paper=g.paper(dark);
    const auto pageFill=desk::color(dark ? 0x0B151F:0xEBF3F6);
    const auto playerPaper=g.paper(AlbumView().ActualTheme()==ElementTheme::Dark);
    const auto chip=contrast ? paper:desk::color(dark ? 0x23303A:0xF0F4F6);
    const auto railFill=contrast ? paper:desk::color(dark ? 0x10171D:0xF4F7F8);
    const auto edge=contrast ? Media::SolidColorBrush(g.ui.UIElementColor(Windows::UI::ViewManagement::UIElementType::WindowText))
                             :desk::color(dark ? 0x3E505B:0xCFDCDF);
    auto transparent=desk::color(0,0);
    if (!clear) {
        g.categoryTimer.Stop();
        g.sheetSource={};
        ++g.settingsRevision;
        CategoryTray().Background(nullptr);
        CategoryLens().Background(nullptr);
        LibraryClose().ClearValue(Control::BackgroundProperty());
        for (auto& card:settingCards_) card.ClearValue(Border::BackgroundProperty());
        for (auto& group:toolGroups_)
            for (auto& action:group.commands) action.button.ClearValue(Control::BackgroundProperty());
        g.redraw.Stop();
        g.sources={};
        g.presetSurface.reset();
        g.featureCover.reset();
        g.banner.reset();
        g.bannerBrush=nullptr;
        BannerGlass().Background(nullptr);
        BannerBevel().Background(nullptr);
        ContinuePlay().Background(desk::color(0xFFFFFF));
        FeaturePeek().Background(desk::color(0x102F3B));
        ContinueBevel().Background(nullptr);
        discardAlbumGlass();
        discardTransportGlass();
        for (auto& wallpaper:g.wallpapers) wallpaper=nullptr;
        for (auto& entry:g.layers) {
            if (auto button=entry.target.try_as<Button>()) button.ClearValue(Control::BackgroundProperty());
        }
        g.layers.clear();
        PaperScene().Background(nullptr);
        LoginScene().Background(nullptr);
        LoginPlate().Background(nullptr);
        DeckPlate().Background(nullptr);
        AlbumTransportLens().Background(nullptr);
        DockTransportLens().Background(nullptr);
        AlbumKeyLight().Background(nullptr);
        DockKeyLight().Background(nullptr);
        DockWindow().Background(nullptr);
        AlbumGlass().Background(nullptr);
        AlbumToolPlate().Background(nullptr);
        MaterialButton().Background(desk::color(0x132838,119));
        FeatureSwitch().Background(desk::color(0x102C38,173));
        ContinueDetail().Background(desk::color(0xFFFFFF,34));
    }
    if (!clear) ClassicCoast().Visibility(Visibility::Visible);
    LoginForm().Margin(clear ? Thickness{36,34,36,34}:Thickness{18,22,18,22});
    if (solid) PaperScene().Background(pageFill);
    SolidRail().Visibility(solid ? Visibility::Visible:Visibility::Collapsed);
    SolidPlayer().Visibility(solid ? TransportBar().Visibility():Visibility::Collapsed);
    Sidebar().Background(enabled ? transparent:railFill);
    EmptyButton().Style(desk::style(L"CallToAction"));
    EmptyButton().CornerRadius(enabled ? CornerRadius{17,17,17,17}:CornerRadius{9,9,9,9});
    FindFace().BorderBrush(edge);
    FindFace().BorderThickness(clear ? Thickness{}:Thickness{1,1,1,1});
    if (!clear) {
        g.findBitmap=nullptr;
        g.findScene.reset();
        FindFace().Background(chip);
    }
    FindPalette().Background(paper);
    LayoutCapsule().Background(!clear && visible(DensityButton()) ? chip:transparent);
    FooterGlass().Background(!clear && solid ? paper:transparent);
    FooterGlass().CornerRadius({20,20,20,20});
    PlaySelected().CornerRadius(enabled ? CornerRadius{18,18,18,18}:CornerRadius{10,10,10,10});
    if (!clear) {
        for (auto const& button:{LocalFilter(),LocalOrder(),PlaySelected()})
            button.ClearValue(Control::BackgroundProperty());
    }
    LocalFilter().Style(desk::style(localFilter_>3 ? L"GlassActiveTool":clear ? L"GlassChoice":L"SoftAction"));
    LocalOrder().Style(desk::style(clear ? L"GlassChoice":L"SoftAction"));
    paintSelection();
    refreshFinder();
    drawSearchArt();
    if (!clear) ChapterQuery().Background(railFill);
    AlbumView().Background(clear ? transparent:solid ?
        desk::color(AlbumView().ActualTheme()==ElementTheme::Dark ? 0x0B151F:0xEBF3F6):playerPaper);
    for (auto const& surface : {AlbumGlass(),DeckPlate(),AlbumToolPlate()}) {
        surface.BorderThickness(solid ? Thickness{1,1,1,1}:Thickness{});
        surface.BorderBrush(solid ? edge:transparent);
        surface.CornerRadius(solid ? CornerRadius{24,24,24,24}:CornerRadius{});
        if (solid) surface.Background(playerPaper);
    }
    if (clear && AlbumView().Visibility()==Visibility::Visible) {
        if (g.colour) g.colour.Stop();
        AlbumColour().Background(nullptr);
        prepareAlbumGlass();
    }
    CaptionPanel().Background(clear ? transparent:playerPaper);
    if (!clear) NotesGlass().Background(railFill);
    TransportBar().Background(enabled ? transparent:paper);
    TransportBar().BorderThickness(enabled ? Thickness{}:Thickness{0,1,0,0});
    LibraryPlate().Background(paper);
    ToolEmpty().Background(clear ? desk::color(dark ? 0x10212E:0xF3FCFE,195):railFill);
    for (auto const& key:{SuggestPlayback(),SuggestSound(),SuggestStyle(),SuggestStorage()}) {
        key.Style(desk::style(clear ? L"GlassChoice":L"SoftAction"));
        key.Padding({12,6,12,6});
        key.CornerRadius({17,17,17,17});
    }
    for (Control const& input: std::vector<Control>{SiteBox(),AccountBox(),PasswordInput()}) {
        input.Background(clear ? desk::color(dark ? 0:0xFFFFFF,dark ? 54:159):railFill);
        input.BorderBrush(clear ? desk::color(0xFFFFFF,dark ? 64:181):edge);
        input.CornerRadius(enabled ? CornerRadius{15,15,15,15}:CornerRadius{9,9,9,9});
    }
    for (auto const& button:{OfflineButton(),TransferButton(),PersonBack(),EditKeywords(),
         DetailButton(),FavoriteButton(),PlayChapter(),After15(),After30(),After60(),AfterCurrent(),
         CountOne(),CountTwo(),CountThree(),CountFive(),CountTen(),
         ExtendSleep(),ExtendTen(),ExtendFifteen(),UseIntro(),UseOutro(),SoundOriginal(),ManageDownloads(),DownloadButton(),
         ImportCaptions(),CueTools(),AlignCue(),EarlierCues(),LaterCues(),ResetCues(),
         RoomLocate(),RateDown(),RateUp(),VolumeMute(),ChangeOutput(),RepeatChapter(),
         RepeatRecent(),HereA(),HereB(),DirectoryLocate(),IntroLess(),IntroMore(),OutroLess(),OutroMore()}) {
        button.Style(desk::style(clear ? L"GlassChoice":L"SoftAction"));
    }
    for (auto const& button:{ApplyMinutes(),ApplyCount()})
        button.CornerRadius(enabled ? CornerRadius{18,18,18,18}:CornerRadius{10,10,10,10});
    for (auto const& choice:{SleepTimeTab(),SleepCountTab()})
        choice.Style(desk::style(enabled ? L"SegmentTab":L"ShelfChoice"));
    styleListening();
    auto preset=desk::style(clear ? L"GlassPreset":L"ShelfChoice");
    for (auto const& button:rateButtons_) button.Style(preset);
    for (auto const& button:sound_.buttons) button.Style(preset);
    for (auto const& button:settingsSound_.buttons) button.Style(preset);
    refreshSoundMarks();
    refreshTabs();
    ScopeButton().Background(clear ? desk::color(0xFFFFFF,dark?24:164):paper);
    ScopeButton().BorderBrush(clear ? desk::color(0xFFFFFF,dark?45:190):edge);
    for (auto const& button:{SleepButton(),SkipButton()})
        button.CornerRadius(enabled ? CornerRadius{17,17,17,17}:CornerRadius{9,9,9,9});
    SignIn().CornerRadius(enabled ? CornerRadius{22,22,22,22}:CornerRadius{10,10,10,10});
    AlbumHeader().CornerRadius(enabled ? CornerRadius{26,26,26,26}:CornerRadius{19,19,19,19});
    if (visible(TransportBar())) layoutTransport();
    if (visible(LibraryOverlay())) glassPopup(LibraryPlate());
    if (visible(FindPalette())) glassPopup(FindPalette());
    queueGlass();
}

void MainWindow::showRuler(int64_t duration,int64_t position,int64_t origin) {
    try {
        Pixels ruler(aud_glass_ruler(duration,position,origin,usesGlass() ? 1u:0u),aud_image_free);
        auto brush=SeekRuler().Background().try_as<ImageBrush>();
        auto bitmap=brush ? brush.ImageSource().try_as<Media::Imaging::WriteableBitmap>():nullptr;
        if (!bitmap) {
            SeekRuler().Background(imageBrush(ruler.get(),512,48));
        } else if (ruler && bitmap.PixelBuffer().Length()==aud_image_size(ruler.get())) {
            auto buffer=bitmap.PixelBuffer();
            std::memcpy(buffer.data(),aud_image_bytes(ruler.get()),buffer.Length());
            bitmap.Invalidate();
        }
    } catch (hresult_error const&) {
        SeekRuler().Background(nullptr);
    }
}

// The ring never participates in hit testing. Keep the native checked
// state, keyboard focus and Narrator's value separate from its movement.
// The anchor and live text update on every event. Only the appearance of
// the card is spring-driven. Neither the spring nor the lens owns input.
void MainWindow::placeReadout(bool dock,double anchor,double top,int direction,bool rate) {
    if (!glass_ || glass_->closed) return;
    auto& g=*glass_;
    auto& face=g.readout;
    const bool jump=direction!=0;
    const auto w=rate ? 158.:jump ? 134.:296., h=rate ? 50.:jump ? 48.:fine_.held ? 98.:80.;
    const auto x=std::round(std::clamp(anchor-w/2,7.,std::max(7.,Root().ActualWidth()-w-7)));
    const auto y=std::round(std::clamp(top-h,2.,std::max(2.,Root().ActualHeight()-h-2)));
    if (ReadoutOverlay().Visibility()!=Visibility::Visible || showingSkip_!=jump || showingRate_!=rate) {
        face.amount={};
        face.last={};
    } else if (jump && glassMoves()) {
        face.amount.value=std::min(0.78,face.amount.value);
        face.amount.speed=0;
        face.last={};
    }
    face.direction=direction;
    face.leaving=false;
    face.anchor=static_cast<float>(std::clamp(anchor-x,18.,w-18));
    showingSkip_=jump;
    showingRate_=rate;
    SeekHint().Width(w);
    SeekHint().Height(h);
    SkipFeedback().Visibility(jump ? Visibility::Visible:Visibility::Collapsed);
    RateFeedback().Visibility(rate ? Visibility::Visible:Visibility::Collapsed);
    SeekLabel().Visibility(jump || rate ? Visibility::Collapsed:Visibility::Visible);
    SeekPlacement().X(x);
    SeekPlacement().Y(y);
    face.linger.Stop();
    if (jump || rate) {
        face.linger.Interval(rate ? 950ms:780ms);
        face.linger.Start();
    }

    // Sample the same immutable wallpaper as the deck. A Retina-style
    // scale is unnecessary for the soft patch. Text stays at native DPI.
    const auto owner=dock ? Root().as<FrameworkElement>():AlbumView().as<FrameworkElement>();
    auto scene=usesGlass() ? (dock && g.dockPlane ? g.dockPlane : !dock && g.albumPlane ? g.albumPlane :
        g.sources[owner.ActualTheme()==ElementTheme::Dark ? 1:0]) : Scene{};
    auto& patch=face.patch;
    if (scene) {
        auto origin=owner.TransformToVisual(Root()).TransformPoint({});
        AudGlassLens spec{static_cast<uint32_t>(w),static_cast<uint32_t>(h),1,
            static_cast<float>(x)-origin.X,static_cast<float>(y)-origin.Y,
            static_cast<float>(owner.ActualWidth()),static_cast<float>(owner.ActualHeight()),
            18,5,readout,1};
        if (scene!=patch.scene || spec.width!=patch.spec.width || spec.scene_width!=patch.spec.scene_width ||
            spec.scene_height!=patch.spec.scene_height || std::abs(spec.left-patch.spec.left)>=5 ||
            std::abs(spec.top-patch.spec.top)>=5) {
            Pixels pixels(aud_glass_render(scene.get(),spec),aud_image_free);
            patch.scene=scene;
            patch.spec=spec;
            patch.brush=imageBrush(pixels.get(),spec.width,spec.height);
        }
    } else patch={};
    if (patch.brush) SeekHint().Background(patch.brush);
    else SeekHint().Background(desk::color(0x102F3B));
    ReadoutOverlay().Visibility(Visibility::Visible);
    tickReadout();
}

void MainWindow::hideReadout(bool animate) {
    if (!glass_ || ReadoutOverlay().Visibility()!=Visibility::Visible) return;
    auto& face=glass_->readout;
    face.linger.Stop();
    face.leaving=true;
    if (!animate) face.amount={};
    tickReadout();
}

void MainWindow::tickReadout() {
    auto& face=glass_->readout;
    if (!face.timer.IsRunning()) face.last={};
    const auto dt=motion::elapsed(face.last);
    const bool running=face.amount.step(face.leaving ? 0.:1.,dt,glassMoves(),
        face.leaving ? AUD_SPRING_LEAVE:AUD_SPRING_CONTROL);
    if (running && !face.timer.IsRunning()) face.timer.Start();
    if (!running) face.timer.Stop();
    if (face.leaving && !running) {
        ReadoutOverlay().Visibility(Visibility::Collapsed);
        SeekHeading().Text(L"");
        SeekPosition().Text(L"");
        SeekDelta().Text(L"");
        SeekHint().Background(nullptr);
        face.patch={};
        showingSkip_=showingRate_=false;
        return;
    }
    const auto p=static_cast<float>(std::clamp(face.amount.value,0.,1.04));
    SeekHint().CenterPoint({face.anchor,static_cast<float>(SeekHint().Height()),0});
    SeekHint().Scale({0.91f+0.09f*p,0.8f+0.2f*p,1});
    SeekHint().Translation({(p-1)*face.direction*14,(1-p)*7,0});
    SeekHint().Opacity(std::min(1.f,p*1.3f));
}

// One reusable texture for the moving lens. Wallpaper coordinates are
// always taken from the settled editor, independent of the results below.
void MainWindow::paintFinder(AudFinderLight state,bool animating) {
    auto& g=*glass_;
    const bool dark=Root().ActualTheme()==ElementTheme::Dark;
    auto field=FindFace();
    auto const& source=g.sources[dark ? 1:0];
    if (!source || !visible(field) || !field.XamlRoot()) return;
    auto point=field.TransformToVisual(Root()).TransformPoint({});
    const float scale=animating ? 1.f:static_cast<float>(std::min(2.,field.XamlRoot().RasterizationScale()));
    AudGlassLens spec{static_cast<uint32_t>(std::round(field.ActualWidth()*scale)),
        static_cast<uint32_t>(std::round(field.ActualHeight()*scale)),scale,point.X,point.Y,
        static_cast<float>(Root().ActualWidth()),static_cast<float>(Root().ActualHeight()),21,0,10,dark?1u:0u};
    if (g.findBitmap && g.findScene.lock()==source && !std::memcmp(&spec,&g.findSpec,sizeof(spec)) &&
        !std::memcmp(&state,&g.findLight,sizeof(state))) return;
    Pixels pixels(aud_glass_finder(source.get(),spec,state),aud_image_free);
    if (!pixels) return;
    if (!g.findBitmap || spec.width!=g.findSpec.width || spec.height!=g.findSpec.height) {
        g.findBitmap=Media::Imaging::WriteableBitmap(spec.width,spec.height);
        ImageBrush texture;
        texture.ImageSource(g.findBitmap);
        texture.Stretch(Media::Stretch::Fill);
        field.Background(texture);
    }
    auto bytes=g.findBitmap.PixelBuffer();
    if (bytes.Length()!=aud_image_size(pixels.get())) return;
    std::memcpy(bytes.data(),aud_image_bytes(pixels.get()),bytes.Length());
    g.findBitmap.Invalidate();
    g.findSpec=spec;
    g.findLight=state;
    g.findScene=source;
}

Media::Brush MainWindow::tabBrush(Grid const& bar,double x,double width) {
    const bool dark=bar.ActualTheme()==ElementTheme::Dark;
    const auto mode=bar==RoomTabs() ? 2u:dark ? 1u:0u;
    const auto field=glass_->albumMode==mode ? glass_->albumPlane:
        glass_->alternateMode==mode ? glass_->alternatePlane:Scene{};
    const bool local=(bar==AlbumTabs() || bar==RoomTabs()) && field;
    const auto scene=local ? field:glass_->sources[dark ? 1:0];
    const auto surface=local ? AlbumView():Root();
    if (usesGlass() && scene && visible(surface)) {
        auto at=bar.TransformToVisual(surface).TransformPoint({static_cast<float>(x),2});
        const auto scale=static_cast<float>(std::min(2.,bar.XamlRoot().RasterizationScale()));
        AudGlassLens spec{static_cast<uint32_t>(std::round(width*scale)),static_cast<uint32_t>(std::round(30*scale)),
            scale,at.X,at.Y,static_cast<float>(surface.ActualWidth()),static_cast<float>(surface.ActualHeight()),
            15,0,bar==SearchModes() || bar==ProgressModes() || bar==SortStrip() ? scopeLens:selection,dark ? 1u:0u};
        Pixels pixels(aud_glass_render(scene.get(),spec),aud_image_free);
        if (auto brush=imageBrush(pixels.get(),spec.width,spec.height)) return brush;
    }
    return desk::color(dark ? 0x15453F:0xD9F3EC);
}

void MainWindow::moveGlassSelection(bool animate) {
    if (!glass_ || !glass_->selectionTimer) return;
    auto& state=*glass_;
    const bool enabled=glassLayout() && visible(Sections()) && visible(BrowserView()) && !compact_;
    if (!enabled) {
        state.selectionTimer.Stop();
        state.selected=nullptr;
        NavLens().Visibility(Visibility::Collapsed);
    }
    Button active{nullptr};
    int index=0;
    for (auto const& button : {NavShelf(),NavListening(),NavCatalog(),NavDownloads(),NavHome(),DiscoverButton()}) {
        if (enabled && index==section_) {
            button.Background(desk::color(0,0));
            active=button;
        } else button.ClearValue(Control::BackgroundProperty());
        ++index;
    }
    if (!active || !visible(active)) return;
    const auto offset=active.TransformToVisual(Sections()).TransformPoint({});
    if (state.selected==active && state.selectionTimer.IsRunning() && state.moving) return;
    const auto slide=animate && state.moving && state.selected && state.selected!=active;
    state.navGoal=offset.Y;
    state.selected=active;
    if (slide) {
        if (!state.selectionTimer.IsRunning()) {
            state.navTick=motion::Clock::now();
            state.selectionTimer.Start();
        }
    } else {
        state.nav={state.navGoal,0};
        state.selectionTimer.Stop();
    }
    paintGlassSelection();
}

void MainWindow::paintGlassSelection() {
    auto& g=*glass_;
    if (!glassLayout() || !visible(g.selected) || !visible(Sections()) ||
        BrowserView().Visibility()!=Visibility::Visible || compact_) {
        g.selectionTimer.Stop();
        NavLens().Visibility(Visibility::Collapsed);
        return;
    }
    if (g.selectionTimer.IsRunning() && !g.nav.step(g.navGoal,motion::elapsed(g.navTick),g.moving,AUD_SPRING_NAV))
        g.selectionTimer.Stop();
    auto h=g.selected.ActualHeight();
    const auto stretch=std::min(4.,std::abs(g.nav.speed)*0.004);
    const auto y=g.nav.value-stretch;
    NavLens().Width(g.selected.ActualWidth());
    NavLens().Height(h+stretch*2);
    NavLens().Visibility(Visibility::Visible);
    Canvas::SetTop(NavLens(),y);
    if (!usesGlass()) {
        NavLens().Background(desk::color(Root().ActualTheme()==ElementTheme::Dark ? 0x15453F:0xD9F3EC));
        return;
    }
    auto scene=g.sources[Root().ActualTheme()==ElementTheme::Dark ? 1:0];
    if (scene) {
        auto point=Sections().TransformToVisual(Root()).TransformPoint({0,static_cast<float>(y)});
        Plane plate{scene,0,0,static_cast<float>(Root().ActualWidth()),static_cast<float>(Root().ActualHeight())};
        auto spec=geometry(g.selected,point,plate,selection,static_cast<float>(h/2));
        Pixels pixels(aud_glass_render(scene.get(),spec),aud_image_free);
        if (auto brush=imageBrush(pixels.get(),spec.width,spec.height)) {
            NavLens().Background(brush);
            return;
        }
    }
    NavLens().Background(desk::color(0x20BA9A,56));
}

// Geometry and XAML brushes are UI-thread objects. Only immutable scenes, the
// small lens descriptions and the owned pixel buffers cross to the worker.
winrt::fire_and_forget MainWindow::drawGlass() {
    auto lifetime=get_strong();
    auto& g=*glass_;
    if (!usesGlass() || !visible(Root())) co_return;
    const auto ticket=g.revision;
    try {
        winrt::apartment_context ui;
        const bool login=LoginView().Visibility()==Visibility::Visible;
        const bool books=BrowserView().Visibility()==Visibility::Visible && !compact_;
        const bool album=AlbumView().Visibility()==Visibility::Visible && !compact_;
        const bool focus=album && room_;
        const bool feature=books && featured_ && visible(ContinuePanel());
        const uint32_t day=Root().ActualTheme()==ElementTheme::Dark ? 1u:0u;
        const auto tone=album && (focus || AlbumView().ActualTheme()==ElementTheme::Dark) ? 1u:day;
        const auto mode=focus ? 2u:tone;
        const auto index=login ? 2u:day;
        auto scenes=g.sources;
        // A dock may remain visible while a different album is open.
        // Use the transport key for every one of its layers.
        const auto dockKey=!login && activePlayer() && visible(TransportBar()) ? playing_.key:std::string{};
        const bool keepDock=!dockKey.empty() && g.dockKey==dockKey;
        auto dockCover=keepDock ? g.dockCover:Scene{};
        const auto dockStyle=(compact_ ? 5u:3u)+day;
        auto dockPlane=keepDock && g.dockMode==dockStyle ? g.dockPlane:Scene{};
        const auto dockPng=!dockKey.empty() && !dockCover ? playing_.artwork:std::vector<uint8_t>{};
        auto cover=album ? g.cover:Scene{};
        const bool returning=album && g.albumMode!=mode && g.alternatePlane && g.alternateMode==mode;
        auto stageImage=returning ? g.alternatePlane:album && g.albumMode==mode ? g.albumPlane:Scene{};
        const auto png=album && !cover ? album_.artwork:std::vector<uint8_t>{};
        const auto featureID=featureVersion_;
        const auto ratio=feature ? static_cast<float>(std::round(100*ContinuePanel().ActualWidth()/ContinuePanel().ActualHeight())/100):0.f;
        auto featureArt=feature && featureID==g.featureVersion ? g.featureCover:Scene{};
        auto banner=feature && featureID==g.featureVersion && g.ratio==ratio && day==g.bannerTheme ? g.banner:Scene{};
        std::vector<uint8_t> featureBytes;
        if (feature && !featureArt) {
            for (auto const& saved:featureImages_)
                if (saved.id==featured_->id) { featureBytes=saved.png; break; }
        }
        std::array<bool,4> needed{};
        needed[index]=true;
        if (album) needed[tone]=true;
        needed[3]=feature;
        co_await winrt::resume_background();
        for (uint32_t i=0;i<needed.size();++i) {
            if (needed[i] && !scenes[i]) scenes[i]=Scene(aud_glass_scene(i,nullptr,0,0,0),aud_glass_free);
        }
        if (feature && !banner && scenes[3]) {
            if (!featureArt && !featureBytes.empty()) featureArt=Scene(aud_glass_scene(5,featureBytes.data(),
                static_cast<uint32_t>(featureBytes.size()),0,0),aud_glass_free);
            banner=Scene(aud_glass_banner(scenes[3].get(),featureArt.get(),ratio,day),aud_glass_free);
        }
        if (!dockPng.empty())
            dockCover=Scene(aud_glass_scene(5,dockPng.data(),static_cast<uint32_t>(dockPng.size()),0,0),aud_glass_free);
        if (dockCover && !dockPlane)
            dockPlane=Scene(aud_glass_album(scenes[day].get(),dockCover.get(),dockStyle),aud_glass_free);
        if (!png.empty() && !cover)
            cover=Scene(aud_glass_scene(5,png.data(),static_cast<uint32_t>(png.size()),0,0),aud_glass_free);
        if (cover && !stageImage)
            stageImage=Scene(aud_glass_album(scenes[tone].get(),cover.get(),mode),aud_glass_free);
        co_await ui;
        if (!usesGlass() || ticket!=g.revision || !scenes[index]) co_return;
        g.sources=scenes;
        if (g.banner!=banner) g.bannerBrush=nullptr;
        g.featureVersion=featureID;
        g.bannerTheme=day;
        g.featureCover=featureArt;
        g.banner=banner;
        g.ratio=ratio;
        if (g.dockPlane!=dockPlane) g.dockBrush=nullptr;
        g.dockCover=dockCover;
        g.dockPlane=dockPlane;
        g.dockMode=dockStyle;
        g.dockKey=dockKey;
        g.cover=cover;
        const bool newStage=g.albumPlane!=stageImage || g.albumMode!=mode;
        if (newStage) {
            // Only the current book survives a change of layout. Switching
            // back can reuse both the blur pyramid and the native wallpaper.
            auto brush=returning ? g.alternateBrush:Brush{nullptr};
            if (album && g.albumPlane) {
                g.alternateMode=g.albumMode;
                g.alternatePlane=g.albumPlane;
                g.alternateBrush=g.albumBrush;
            } else if (!album || returning) {
                g.alternatePlane.reset();
                g.alternateBrush=nullptr;
            }
            g.albumBrush=brush;
        }
        g.albumPlane=stageImage;
        g.albumMode=mode;
        auto wallpaper=[&](uint32_t id) {
            if (!g.wallpapers[id]) g.wallpapers[id]=sceneBrush(scenes[id],id!=2);
            return g.wallpapers[id];
        };
        auto at=[this](FrameworkElement const& view) {
            return view.TransformToVisual(Root()).TransformPoint({});
        };
        auto plane=[&](FrameworkElement const& view, Scene const& source) {
            const auto point=at(view);
            return Plane{source,point.X,point.Y,static_cast<float>(view.ActualWidth()),static_cast<float>(view.ActualHeight())};
        };
        auto page=plane(Root(),scenes[index]);
        std::vector<Layer> layers;
        auto add=[&](FrameworkElement const& view,Plane const& src,Role role,float radius,float inset=0) {
            if (!visible(view) || !src.scene || src.width<1 || src.height<1) return;
            auto origin=at(view);
            if (role==reading || role==previewLine) {
                origin=at(RoomLines());
                origin.Y+=static_cast<float>(roomMarkerGoal_);
            }
            auto spec=geometry(view,origin,src,role,radius,inset);
            auto& item=layers.emplace_back(Layer{view,spec,src.scene});
            auto reuse=[&](auto const& entries) {
                for (auto const& old:entries) {
                    if (old.target==view && old.scene==src.scene && !std::memcmp(&spec,&old.spec,sizeof(spec))) {
                        item.brush=old.brush;
                        return;
                    }
                }
            };
            reuse(g.layers);
            if (album && !item.brush && mode==g.priorMode) reuse(g.priorControls);
        };
        auto addJacket=[&](Border const& edge,Scene const& image,float radius,Button const& key=nullptr) {
            if (!image || !visible(edge)) return;
            auto art=plane(edge,image);
            uint32_t w{},h{};
            if (aud_glass_pixels(image.get(),&w,&h) && w && h) {
                // Match the native aspect-fill crop instead of squeezing
                // a portrait or square cover into the frame.
                const auto zoom=std::max(art.width/w,art.height/h);
                art.left+=(art.width-zoom*w)/2;
                art.top+=(art.height-zoom*h)/2;
                art.width=zoom*w;
                art.height=zoom*h;
                add(edge,art,jacket,radius);
                if (key) add(key,art,coverKey,24);
            }
        };
        if (login) {
            page=plane(LoginView(),scenes[index]);
            const float factor=std::max(page.width/3,page.height/2);
            page.left+=(page.width-factor*3)/2;
            page.top+=(page.height-factor*2)/2;
            page.width=factor*3;
            page.height=factor*2;
            add(LoginPlate(),page,loginForm,32,9);
            add(MaterialButton(),page,inverse,18);
            add(SignIn(),page,primary,22);
        } else {
            if (books) {
                add(Sidebar(),page,rail,26,8);
                refreshFinder();
                if (visible(FooterGlass())) add(FooterGlass(),page,selectionBar,20,6);
                if (visible(PlaySelected())) add(PlaySelected(),page,primary,17);
                if (visible(DensityButton())) add(LayoutCapsule(),page,browseTrack,17);
                moveGlassSelection(false);
                if (visible(HomeHeading())) add(FeedStrip(),page,control,17);
                if (visible(CatalogBar())) {
                    add(SearchModes(),page,browseTrack,17);
                    add(ProgressModes(),page,browseTrack,17);
                    if (visible(LocalOptions())) {
                        add(LocalFilter(),page,localFilter_>3 ? scopeLens:browseTrack,17);
                        add(LocalOrder(),page,browseTrack,17);
                    }
                    if (visible(OrderBar())) add(SortStrip(),page,browseTrack,17);
                    drawTab(5);
                }
                for (size_t i=0;i<3;++i) drawTab(i);
                if (visible(HomeShortcuts())) {
                    for (auto const& child : HomeButtons().Children()) {
                        auto button=child.as<Button>();
                        button.CornerRadius({22,22,22,22});
                        add(button,page,control,22);
                    }
                }
                if (feature && banner) {
                    auto photo=plane(ContinuePanel(),banner);
                    add(BannerBevel(),photo,jacket,18);
                    addJacket(ContinueBevel(),featureArt,9);
                    add(ContinuePlay(),photo,pearl,18);
                    add(FeaturePeek(),photo,readout,17);
                    add(FeatureSwitch(),photo,inverse,16);
                    add(ContinueDetail(),photo,inverse,18);
                }
            }
            if (album) {
                const auto stage=plane(AlbumView(),stageImage ? stageImage:scenes[tone]);
                if (focus) {
                    add(RoomAura(),plane(RoomFrame(),cover),roomLight,16);
                    if (glassMoves()) add(RoomReflection(),plane(RoomFrame(),cover),soundLight,16,1);
                    addJacket(RoomGlass(),cover,15,RoomKey());
                } else if (visible(AlbumBody()) && AlbumHeader().Opacity()>0) {
                    add(AlbumAura(),plane(CoverFrame(),cover),albumLight,11);
                    if (glassMoves()) add(AlbumReflection(),plane(CoverFrame(),cover),soundLight,11);
                    addJacket(CoverGlass(),cover,11,CoverKey());
                }
                if (visible(AlbumBody())) {
                    add(AlbumGlass(),stage,albumCard,26);
                    add(AlbumTabs(),stage,control,17);
                    if (readingNotes_) add(NotesGlass(),stage,albumCard,22);
                    else add(ChapterQuery(),stage,field,18);
                    add(ReadAlong(),stage,control,18);
                    add(DownloadPlate(),stage,settingsCard,16);
                    add(ManageDownloads(),stage,control,16);
                    add(DownloadButton(),stage,control,17);
                }
                if (focus) {
                    add(RoomTabs(),stage,control,17);
                    add(RoomArrows(),stage,control,17);
                    add(RoomLocate(),stage,selection,17);
                    if (visible(RoomMarker()))
                        add(RoomMarker(),stage,roomManual_>=0 || roomCurrent_<0 ? previewLine:reading,21);
                }
                add(DeckPlate(),stage,player,26,5);
                add(AlbumToolPlate(),stage,control,24);
                add(FocusButton(),stage,focus ? selection:control,18);
                add(AlbumTransportLens(),stage,transportGroup,26,3);
                add(AlbumKeyLight(),stage,keyLight,22,1);
                add(ToggleAudio(),stage,playKey,24);
            }
            if (visible(TransportBar())) {
                auto deck=plane(Root(),dockPlane ? dockPlane:scenes[day]);
                addJacket(NowGlass(),dockCover,8);
                add(TransportBar(),deck,compact_ ? miniature:player,compact_ ? 26.f:27.f,compact_ ? 6.f:7.f);
                if (compact_) {
                    add(DockWindow(),deck,accessory,21,2);
                    if (!singleLine_) {
                        const auto speed=transportRate_.token && (transportRate_.percent!=100 || transportRate_.independent);
                        const auto skip=toolIndicators_.intro || toolIndicators_.outro;
                        const auto sound=toolIndicators_.fast || !toolIndicators_.effect.empty();
                        const auto timer=sleep_.mode==1 || sleep_.mode==2;
                        add(NowSpeed(),deck,speed ? selection:accessory,15);
                        add(NowSkip(),deck,skip ? selection:accessory,15);
                        add(NowEffects(),deck,sound ? selection:accessory,15);
                        add(NowTimer(),deck,timer ? selection:accessory,16);
                    }
                    add(MiniAura(),plane(NowFrame(),dockCover),albumLight,8);
                    if (glassMoves() && miniLights_) add(MiniReflection(),plane(NowFrame(),dockCover),soundLight,8);
                }
                add(DockTransportLens(),deck,transportGroup,26,3);
                add(DockKeyLight(),deck,keyLight,22,1);
                add(NowToggle(),deck,playKey,24);
            }
        }
        co_await winrt::resume_background();
        for (auto& item:layers) {
            if (!item.brush) item.pixels=Pixels(aud_glass_render(item.scene.get(),item.spec),aud_image_free);
        }
        co_await ui;
        if (!usesGlass() || ticket!=g.revision) co_return;
        // Present the new backdrop and all its lenses in one UI turn.
        if (feature && banner && !g.bannerBrush) g.bannerBrush=sceneBrush(banner);
        BannerGlass().Background(g.bannerBrush);
        if (login) {
            LoginScene().Background(wallpaper(2));
            ClassicCoast().Visibility(Visibility::Collapsed);
        } else {
            if (compact_ && dockPlane && !g.dockBrush) g.dockBrush=sceneBrush(dockPlane);
            PaperScene().Background(compact_ && g.dockBrush ? g.dockBrush:wallpaper(day));
            if (album) {
                const bool arriving=stageImage && !g.albumBrush;
                if (arriving) g.albumBrush=sceneBrush(stageImage);
                AlbumView().Background(wallpaper(tone));
                AlbumColour().Background(g.albumBrush);
                if (arriving && glassMoves()) {
                    using namespace Media::Animation;
                    if (g.colour) g.colour.Stop();
                    g.colour=Storyboard();
                    DoubleAnimation fade;
                    fade.From(0.);
                    fade.To(1.);
                    fade.Duration(DurationHelper::FromTimeSpan(240ms));
                    fade.FillBehavior(FillBehavior::Stop);
                    CubicEase easing;
                    easing.EasingMode(EasingMode::EaseOut);
                    fade.EasingFunction(easing);
                    Storyboard::SetTarget(fade,AlbumColour());
                    Storyboard::SetTargetProperty(fade,L"Opacity");
                    g.colour.Children().Append(fade);
                    g.colour.Begin();
                }
                RoomField().Opacity(focus && g.albumBrush ? 0.:1.);
            }
            LoginScene().Background(nullptr);
            LoginPlate().Background(nullptr);
        }
        if (login) PaperScene().Background(nullptr);
        if (!album) {
            AlbumView().Background(nullptr);
            AlbumColour().Background(nullptr);
        }
        // Release the previous full-resolution wallpaper, including the
        // sign-in illustration, once the replacement has reached the UI.
        for (size_t i=0; i<needed.size(); ++i) {
            if (needed[i] || (i==3 && !login)) continue;
            g.wallpapers[i]=nullptr;
            g.sources[i].reset();
        }
        for (auto const& old:g.layers) {
            if ((old.spec.role==jacket || old.spec.role==albumLight || old.spec.role==roomLight || old.spec.role==soundLight) &&
                std::none_of(layers.begin(),layers.end(),[&](auto const& layer) {
                    return layer.target==old.target;
                })) paint(old.target,nullptr);
            if ((old.spec.role==selection || old.spec.role==coverKey || old.spec.role==accessory) &&
                std::none_of(layers.begin(),layers.end(),[&](auto const& layer){ return layer.target==old.target; })) {
                if (auto button=old.target.try_as<Control>()) {
                    button.ClearValue(Control::BackgroundProperty());
                    if (button==NowTimer() && !compact_ && (sleep_.mode==1 || sleep_.mode==2))
                        button.Background(desk::color(0x20BA9A,42));
                }
            }
        }
        for (auto& layer:layers) {
            if (!layer.brush && layer.pixels) {
                layer.brush=imageBrush(layer.pixels.get(),layer.spec.width,layer.spec.height);
                layer.pixels.reset();
            }
            if (layer.brush) paint(layer.target,layer.brush);
        }
        if (!album || mode!=g.presentedMode) {
            g.priorControls.clear();
            if (album && g.presentedMode<3) {
                // Keep only controls sampling the adjacent album field,
                // never the artwork, library or a transient text surface.
                for (auto const& layer:g.layers)
                    if (layer.scene && layer.scene==g.alternatePlane &&
                        layer.spec.role!=reading && layer.spec.role!=previewLine)
                        g.priorControls.push_back(layer);
            }
            g.priorMode=album ? g.presentedMode:3u;
            g.presentedMode=album ? mode:3u;
        }
        g.layers=std::move(layers);
        if (album && newStage) drawTab(focus ? 4:3,true);
        realignReadout();
        refreshGlassRows();
    } catch (hresult_error const&) {
        // A closed window or lost compositor must not interrupt playback.
    }
}

void MainWindow::setSleeve(size_t row,std::vector<uint8_t> const& bytes) {
    if (row>=actions_.size() || bytes.empty() || bytes.size()>32*1024*1024) return;
    actions_[row].largeCover=grid_;
    if (actions_[row].edge) actions_[row].edge.Tag(nullptr);
    actions_[row].png=std::make_shared<const std::vector<uint8_t>>(bytes);
}

// Only visible thumbnails need pixels. The native decoder and the optical
// sampler use the same response. A new page invalidates the mount, even if
// its first item happens to have the same title or use the same row index.
winrt::fire_and_forget MainWindow::paintSleeve(size_t row) {
    auto lifetime=get_strong();
    if (!usesGlass() || row>=actions_.size() || row>=covers_.size()) co_return;
    try {
        const auto cover=covers_[row];
        const auto edge=actions_[row].edge;
        const auto png=actions_[row].png;
        if (!edge || !png || !cover.IsLoaded() || !cover.XamlRoot() || edge.Tag()) co_return;
        const auto image=cover.Source().try_as<Media::Imaging::BitmapSource>();
        if (!image || image.PixelWidth()<1) co_return;
        const auto serial=serial_;
        const auto ticket=++glass_->rowImage;
        edge.Tag(box_value(ticket));
        const auto scale=std::min(2.,cover.XamlRoot().RasterizationScale());
        AudGlassLens spec{static_cast<uint32_t>(std::round((cover.Width()+14)*scale)),
            static_cast<uint32_t>(std::round((cover.Height()+14)*scale)),static_cast<float>(scale),
            0,0,0,0,8,7,sleeve,cover.ActualTheme()==ElementTheme::Dark ? 1u:0u};
        const auto w=static_cast<float>(cover.Width()), h=static_cast<float>(cover.Height());
        const auto side=static_cast<float>(actions_[row].play.Width());
        const bool tiled=grid_;
        const bool favorite=tiled && actions_[row].saveLens!=nullptr;
        const float tagWidth=tiled && actions_[row].badge ? static_cast<float>(actions_[row].badge.Width()):76.f;
        winrt::apartment_context ui;
        co_await winrt::resume_background();
        Scene artwork(aud_glass_scene(5,png->data(),static_cast<uint32_t>(png->size()),0,0),aud_glass_free);
        Pixels pixels(aud_glass_render(artwork.get(),spec),aud_image_free);
        // Both controls refract the same centered crop as the native Image.
        uint32_t width{},height{};
        aud_glass_pixels(artwork.get(),&width,&height);
        AudGlassLens key{},tag{},option{},heart{};
        Pixels disc,clock,more,heartFace;
        if (width && height) {
            const auto zoom=std::max(w/width,h/height);
            const auto left=(zoom*width-w)*0.5f,top=(zoom*height-h)*0.5f;
            const auto px=[scale](float n) {return static_cast<uint32_t>(std::round(n*scale));};
            key={px(side),px(side),static_cast<float>(scale),
                left+(tiled ? w-9-side:(w-side)*0.5f),top+(tiled ? h-9-side:(h-side)*0.5f),
                zoom*width,zoom*height,side*0.5f,0,playKey,1};
            disc=Pixels(aud_glass_render(artwork.get(),key),aud_image_free);
            if (tiled) {
                tag={px(tagWidth),px(24),static_cast<float>(scale),left+8,top+8,zoom*width,zoom*height,12,0,readout,1};
                clock=Pixels(aud_glass_render(artwork.get(),tag),aud_image_free);
                option={px(31),px(31),static_cast<float>(scale),left+9,top+h-42,zoom*width,zoom*height,15.5f,0,readout,1};
                more=Pixels(aud_glass_render(artwork.get(),option),aud_image_free);
                if (favorite) {
                    heart={px(28),px(28),static_cast<float>(scale),left+w-35,top+7,zoom*width,zoom*height,14,0,readout,1};
                    heartFace=Pixels(aud_glass_render(artwork.get(),heart),aud_image_free);
                }
            }
        }
        co_await ui;
        if (unbox_value_or<uint64_t>(edge.Tag(),0)!=ticket) co_return;
        if (!usesGlass() || serial!=serial_ || !cover.IsLoaded() || row>=actions_.size() ||
            actions_[row].edge!=edge || actions_[row].png!=png || cover.Source()!=image) {
            edge.Tag(nullptr);
            co_return;
        }
        actions_[row].artwork=std::move(artwork);
        if (selectedBook()==static_cast<int>(row) && currentSection()==AUD_CATALOG) paintSelection();
        if (auto brush=imageBrush(pixels.get(),spec.width,spec.height)) edge.Background(brush);
        if (auto brush=imageBrush(disc.get(),key.width,key.height)) actions_[row].play.Background(brush);
        if (actions_[row].secondary && more) {
            if (auto brush=imageBrush(more.get(),option.width,option.height)) actions_[row].secondary.Background(brush);
        }
        if (actions_[row].saveLens && heartFace) {
            if (auto tint=imageBrush(heartFace.get(),heart.width,heart.height)) actions_[row].saveLens.Background(tint);
        }
        if (actions_[row].badge && clock) {
            if (auto brush=imageBrush(clock.get(),tag.width,tag.height)) actions_[row].badge.Background(brush);
        }
    } catch (hresult_error const&) {
        // The original native image remains visible if the view was removed.
    }
}

// The twelve text-free bindings belong to this window and can be shared
// by unrelated rows. No cover data is used or retained in these brushes.
Media::ImageBrush MainWindow::jacketPrint(std::string const& id) {
    if (!usesGlass() || !glass_) return nullptr;
    uint32_t hash=2166136261u;
    for (unsigned char c:id) hash=(hash^c)*16777619u;
    auto key=hash%12;
    auto& paper=glass_->prints[key];
    if (!paper) {
        Pixels pixels(aud_glass_bookplate(key),aud_image_free);
        paper=imageBrush(pixels.get(),256,312);
    }
    return *paper;
}

void MainWindow::paintSelection() {
    auto selected=selectedBook();
    const auto source=usesGlass() && currentSection()==AUD_CATALOG && selected>=0 &&
        static_cast<size_t>(selected)<actions_.size() && actions_[selected].book==highlightedBook_ ?
        actions_[selected].artwork:Scene{};
    if (!source) {
        reflectedCover_.reset();
        FooterColour().Visibility(Visibility::Collapsed);
        FooterColour().Source(nullptr);
        return;
    }
    const bool night=Root().ActualTheme()==ElementTheme::Dark;
    if (source==reflectedCover_.lock() && night==reflectedNight_) return;
    Pixels reflection(aud_glass_catalog_reflection(source.get(),night ? 1u:0u),aud_image_free);
    auto brush=imageBrush(reflection.get(),640,120);
    if (!brush) return;
    reflectedCover_=source;
    reflectedNight_=night;
    FooterColour().Source(brush.ImageSource());
    FooterColour().Visibility(Visibility::Visible);
    FooterColour().OpacityTransition(nullptr);
    if (glassMoves()) {
        FooterColour().Opacity(0);
        ScalarTransition fade;
        fade.Duration(210ms);
        FooterColour().OpacityTransition(fade);
    }
    FooterColour().Opacity(1.);
}

// Paint only the current and pointed items. Keep the previous plate
// moving while its destination is sampled. The tag belongs to this one
// decoration and is cleared on reuse, scroll-out, sign-out and teardown.
winrt::fire_and_forget MainWindow::paintRow(Border target,bool album,bool hover,Windows::Foundation::Rect rect) {
    auto lifetime=get_strong();
    auto& g=*glass_;
    if (!usesGlass() || rect.Width<9 || rect.Height<9) co_return;
    try {
        const auto request=++g.rowImage;
        target.Tag(box_value(request));
        if (!target.Background()) {
            target.CornerRadius({15,15,15,15});
            target.Background(desk::color(hover ? 0xFFFFFF:0x24C4A1,hover ? 31:53));
        }
        auto host=album ? AlbumView().as<FrameworkElement>():Root().as<FrameworkElement>();
        auto dark=host.ActualTheme()==ElementTheme::Dark;
        auto scene=album && g.albumPlane ? g.albumPlane:g.sources[dark ? 1:0];
        auto parent=target.Parent().try_as<FrameworkElement>();
        if (!scene || !parent || !visible(host)) co_return;
        auto start=parent.TransformToVisual(host).TransformPoint({rect.X,rect.Y});
        const auto scale=std::min({2.,host.XamlRoot().RasterizationScale(),std::sqrt(440000./(rect.Width*rect.Height))});
        AudGlassLens spec{static_cast<uint32_t>(std::round(rect.Width*scale)),
            static_cast<uint32_t>(std::round(rect.Height*scale)),static_cast<float>(scale),start.X,start.Y,
            static_cast<float>(host.ActualWidth()),static_cast<float>(host.ActualHeight()),
            15,2,hover ? hoveredItem:selectedItem,dark ? 1u:0u};
        winrt::apartment_context ui;
        co_await winrt::resume_background();
        Pixels pixels(aud_glass_render(scene.get(),spec),aud_image_free);
        co_await ui;
        if (usesGlass() && target.IsLoaded() && unbox_value_or<uint64_t>(target.Tag(),0)==request) {
            if (auto brush=imageBrush(pixels.get(),spec.width,spec.height)) {
                target.CornerRadius({0,0,0,0});
                target.Background(brush);
            }
        }
    } catch (hresult_error const&) {
        // The list can be removed while the worker is sampling the field.
    }
}

// The selected capsule sits under the real toggle button. Reuse the
// rendered tool surface so it cannot bring any underlying text into focus.
void MainWindow::paintPreset(Border const& ring) {
    if (!usesGlass() || ring.Visibility()!=Visibility::Visible) return;
    const auto dark=ring.ActualTheme()==ElementTheme::Dark;
    ring.Background(desk::color(dark ? 0x165046:0xB6F4DC));
    auto& g=*glass_;
    if (g.sheetSource.scene && visible(ring) &&
        (settingsSound_.ring==ring || readingScale_.ring==ring ||
        std::any_of(settings_.begin(),settings_.end(),[&](auto const& row){return row.ring==ring;}))) {
        const auto point=ring.TransformToVisual(LibraryPlate()).TransformPoint({});
        auto spec=geometry(ring,point,g.sheetSource,chosenPreset,16);
        Pixels image(aud_glass_render(g.sheetSource.scene.get(),spec),aud_image_free);
        if (auto brush=imageBrush(image.get(),spec.width,spec.height)) {
            ring.BorderThickness({});
            ring.Background(brush);
        }
        return;
    }
    auto host=g.presetHost.get();
    if (!host || !g.presetSurface || !visible(host) || !visible(ring) ||
        (ring==RateHighlight() ? host!=RateContent():ring==SoundRing() ? host!=SoundContent():
            ring==SleepModeRing() ? host!=SleepContent():
            ring==IntroRing() || ring==OutroRing() ? host!=SkipContent():host!=JumpContent())) return;
    try {
        const auto point=ring.TransformToVisual(host).TransformPoint({});
        Plane plane{g.presetSurface,0,0,static_cast<float>(host.ActualWidth()),static_cast<float>(host.ActualHeight())};
        const auto spec=geometry(ring,point,plane,chosenPreset,16);
        Pixels face(aud_glass_render(g.presetSurface.get(),spec),aud_image_free);
        if (auto brush=imageBrush(face.get(),spec.width,spec.height)) {
            ring.BorderThickness(Thickness{});
            ring.Background(brush);
        }
    } catch (hresult_error const&) {
        // A detached popover keeps its readable solid selection.
    }
}

// Settings are sampled from the one frozen, application-owned background.
// Nested settings roles in the optical renderer see only the frost level.
void MainWindow::styleCommand(Button const& button,Border const& badge,BitmapIcon const& arrow,uint32_t palette) {
    if (!glass_ || !usesGlass()) return;
    auto& g=*glass_;
    if (palette>=g.badges.size()) palette=0;
    auto& paintBadge=g.badges[palette];
    if (!paintBadge) {
        Pixels raw(aud_glass_badge(palette),aud_image_free);
        paintBadge=imageBrush(raw.get(),120,120);
    }
    if (paintBadge) {
        badge.Background(paintBadge);
        badge.CornerRadius({});
        badge.Child().as<BitmapIcon>().Foreground(desk::color(0xFFFFFF));
    }
    auto move=[weak=get_weak(),symbol=winrt::make_weak(badge),end=winrt::make_weak(arrow)](bool on) {
        auto self=weak.get();
        if (!self) return;
        auto mark=symbol.get();
        auto hint=end.get();
        if (!mark || !hint) return;
        const bool animated=self->glassMoves();
        auto adjust=[animated](FrameworkElement const& view,float x,float y) {
            if (animated) {
                Vector3Transition shift;
                shift.Duration(225ms);
                view.TranslationTransition(shift);
            } else view.TranslationTransition(nullptr);
            view.Translation({animated ? x:0.f,animated ? y:0.f,0});
        };
        adjust(mark,0,on ? -2.f:0.f);
        adjust(hint,on ? 3.f:0.f,0);
        hint.Opacity(on ? 1.:0.68);
    };
    button.PointerEntered([move](auto&&,auto&&){move(true);});
    button.PointerExited([move](auto&&,auto&&){move(false);});
    button.GotFocus([move](auto&& sender,auto&&) {
        if (sender.template as<Button>().FocusState()==FocusState::Keyboard) move(true);
    });
    button.LostFocus([move](auto&&,auto&&){move(false);});
}

void MainWindow::placeCategoryLens(bool animate) {
    if (!glass_ || glass_->closed) return;
    auto& g=*glass_;
    auto face=CategoryLens();
    auto chosen=std::find_if(toolGroups_.begin(),toolGroups_.end(),[this](auto const& row) {
        return unbox_value_or<bool>(row.tab.Tag(),false) && row.card.Visibility()==Visibility::Visible &&
            row.tab.Visibility()==Visibility::Visible;
    });
    if (!glassLayout() || CategoryRail().Visibility()!=Visibility::Visible ||
        chosen==toolGroups_.end() || !visible(chosen->tab)) {
        g.categoryTimer.Stop();
        g.categoryChosen=false;
        face.Visibility(Visibility::Collapsed);
        return;
    }
    const auto tab=chosen->tab;
    const auto y=tab.TransformToVisual(CategoryTray()).TransformPoint({}).Y;
    const auto active=g.categoryChosen && glassMoves() && animate;
    g.categoryChosen=true;
    g.categoryGoal=y;
    face.Visibility(Visibility::Visible);
    if (!active) {
        g.categoryTimer.Stop();
        g.category={y,0};
        face.Background(desk::color(tab.ActualTheme()==ElementTheme::Dark ? 0x165046:0xBBF0E2));
    } else if (!g.categoryTimer.IsRunning()) {
        g.categoryTick=motion::Clock::now();
        g.categoryTimer.Start();
    }
    animateCategoryLens();
}

void MainWindow::animateCategoryLens() {
    auto& state=*glass_;
    auto face=CategoryLens();
    if (!state.categoryChosen || !glassLayout() || !visible(LibraryPlate())) {
        state.categoryTimer.Stop();
        return;
    }
    auto& y=state.category;
    const auto dt=motion::elapsed(state.categoryTick);
    const bool live=y.step(state.categoryGoal,dt,glassMoves(),AUD_SPRING_NAV);
    const float stretch=static_cast<float>(std::min(0.22,std::abs(y.speed)*0.000115));
    face.Translation({0,static_cast<float>(y.value),0});
    face.CenterPoint({static_cast<float>(face.ActualWidth()/2),20.5f,0});
    face.Scale({1-stretch*0.14f,1+stretch,1});
    if (!live) state.categoryTimer.Stop();
}

winrt::fire_and_forget MainWindow::paintLibrary() {
    auto lifetime=get_strong();
    if (!glass_ || !usesGlass()) co_return;
    auto& g=*glass_;
    const auto ticket=++g.settingsRevision;
    const auto scene=g.sheetSource;
    if (!scene.scene || !visible(LibraryPlate()) || LibraryOverlay().Visibility()!=Visibility::Visible) co_return;
    try {
        winrt::apartment_context ui;
        // Coalesce the scroll, layout and selection changes in a panel reply.
        co_await winrt::resume_after(16ms);
        co_await ui;
        if (!usesGlass() || g.settingsRevision!=ticket || !visible(LibraryPlate())) co_return;
        std::vector<Layer> items;
        auto add=[&](FrameworkElement const& target,Role role,float radius,float inset) {
            if (!visible(target)) return;
            auto pos=target.TransformToVisual(LibraryPlate()).TransformPoint({});
            if (role==category) {
                pos=CategoryTray().TransformToVisual(LibraryPlate()).TransformPoint({});
                pos.X+=10;
                pos.Y+=static_cast<float>(g.categoryGoal);
            }
            if (pos.Y+target.ActualHeight()<0 || pos.Y>LibraryPlate().ActualHeight()) return;
            auto spec=geometry(target,pos,scene,role,radius,inset);
            if (!spec.width || !spec.height) return;
            items.emplace_back(Layer{target,spec,scene.scene});
        };
        add(LibraryClose(),primary,18,0);
        if (CategoryRail().Visibility()==Visibility::Visible) {
            // The category can be added before its first arrange pass.
            // Resolve the actual tab rect now, after the dispatch turn.
            if (!g.categoryChosen) {
                placeCategoryLens(false);
                if (g.categoryChosen) CategoryTray().UpdateLayout();
            }
            add(CategoryTray(),settingsRail,24,3);
            add(CategoryLens(),category,20,0);
            for (auto const& group:toolGroups_) {
                if (group.card.Visibility()!=Visibility::Visible) continue;
                for (auto const& entry:group.commands) add(entry.button,settingsCard,17,1.5f);
            }
        }
        if (ToolEmpty().Visibility()==Visibility::Visible) add(ToolEmpty(),settingsCard,22,2);
        if (nowSettings_.play) add(nowSettings_.play,playKey,23,0);
        for (auto const& card:settingCards_) add(card,settingsCard,17,1.5f);
        for (auto const& row:settings_) if (row.ring) add(row.ring,chosenPreset,16,0);
        if (settingsSound_.ring) add(settingsSound_.ring,chosenPreset,16,0);
        if (readingScale_.host) add(readingScale_.ring,chosenPreset,16,0);
        co_await winrt::resume_background();
        for (auto& layer:items)
            layer.pixels=Pixels(aud_glass_render(layer.scene.get(),layer.spec),aud_image_free);
        co_await ui;
        if (!usesGlass() || ticket!=g.settingsRevision || !visible(LibraryPlate())) co_return;
        for (auto& layer:items) {
            auto brush=imageBrush(layer.pixels.get(),layer.spec.width,layer.spec.height);
            if (!brush) continue;
            if (layer.spec.role==settingsCard) {
                if (auto button=layer.target.try_as<Button>()) button.BorderThickness({});
                else if (auto card=layer.target.try_as<Border>()) card.BorderThickness({});
            }
            paint(layer.target,brush);
        }
    } catch (hresult_error const&) {
        // The native style remains readable on a detached or closing sheet.
    }
}

// Sample an already composited, bounded app viewport once per opening.
// The entire overlay is a sibling of PageScene. The sign-in path uses
// only the illustration, never a bitmap of editable or protected fields.
winrt::fire_and_forget MainWindow::glassPopup(FrameworkElement target,bool resizing) {
    auto lifetime=get_strong();
    auto& g=*glass_;
    // A detached flyout may finish closing after the settings sheet
    // opens. Its cancellation ticket must never invalidate the sheet.
    const bool library=target==LibraryPlate();
    const bool search=target==FindPalette();
    auto& generation=library ? g.sheetLoad:search ? g.finderLoad:g.popup;
    const auto ticket=++generation;
    if (library) {
        ++g.settingsRevision;
        if (!resizing) g.sheetSource={};
    } else if (!search) {
        g.presetSurface.reset();
        g.presetHost=weak_ref<FrameworkElement>{};
    }
    try {
        const auto fallback=[&] {
            paint(target,g.paper(target.ActualTheme()==ElementTheme::Dark));
        };
        // Preserve the preceding frost during a live resize. The ticket
        // coalesces intermediate frames before capturing PageScene again.
        if (!resizing || !g.sheetSource.scene) fallback();
        if (!usesGlass()) co_return;
        auto login=LoginView().Visibility()==Visibility::Visible;
        winrt::apartment_context ui;
        co_await winrt::resume_after(45ms);
        co_await ui;
        if (!usesGlass() || ticket!=generation || !visible(target) ||
            login!=(LoginView().Visibility()==Visibility::Visible)) co_return;
        Plane page;
        Point origin{};
        if (login) {
            page={g.sources[2],0,0,static_cast<float>(target.ActualWidth()),static_cast<float>(target.ActualHeight())};
        } else {
            const auto width=static_cast<float>(PageScene().ActualWidth());
            const auto height=static_cast<float>(PageScene().ActualHeight());
            if (width<2 || height<2) co_return;
            const auto shrink=std::min(1.f,1440.f/std::max(width,height));
            Media::Imaging::RenderTargetBitmap bitmap;
            co_await bitmap.RenderAsync(PageScene(),static_cast<int>(width*shrink),static_cast<int>(height*shrink));
            if (!usesGlass() || ticket!=generation || LoginView().Visibility()==Visibility::Visible) co_return;
            auto pixels=co_await bitmap.GetPixelsAsync();
            auto w=bitmap.PixelWidth();
            auto h=bitmap.PixelHeight();
            if (!usesGlass() || ticket!=generation || !visible(target)) co_return;
            try {
                origin=target.TransformToVisual(PageScene()).TransformPoint({});
            } catch (hresult_error const&) {
                // A flyout can be hosted in a separate native popup root.
                origin={static_cast<float>((width-target.ActualWidth())/2),
                        static_cast<float>((height-target.ActualHeight())/2)};
            }
            co_await winrt::resume_background();
            page={Scene(aud_glass_scene(6,pixels.data(),pixels.Length(),w,h),aud_glass_free),0,0,width,height};
            co_await ui;
        }
        if (!page.scene || !usesGlass() || ticket!=generation || !visible(target)) co_return;
        const bool grid=target==RateContent() || target==SoundContent() || target==JumpContent() ||
            target==SleepContent() || target==SkipContent();
        auto spec=geometry(target,origin,page,library ? sheet:search ? finderSheet:toolTray,
                           library || search ? 22.f:16.f,search ? 8.f:0.f);
        std::vector<Layer> tiles;
        if (target==MiniToolsContent()) {
            for (auto const& tool:miniTools_) {
                auto p=tool.key.TransformToVisual(target).TransformPoint({});
                p.X+=origin.X;
                p.Y+=origin.Y;
                tiles.emplace_back(Layer{tool.key,geometry(tool.key,p,page,settingsCard,17,1.5f),page.scene});
            }
        }
        co_await winrt::resume_background();
        for (auto& tile:tiles)
            tile.pixels=Pixels(aud_glass_render(tile.scene.get(),tile.spec),aud_image_free);
        Pixels result(aud_glass_render(page.scene.get(),spec),aud_image_free);
        Scene selectionSurface;
        if (grid && result) {
            selectionSurface=Scene(aud_glass_scene(6,aud_image_bytes(result.get()),aud_image_size(result.get()),
                spec.width,spec.height),aud_glass_free);
        }
        co_await ui;
        if (usesGlass() && ticket==generation && visible(target) && result) {
            if (auto brush=imageBrush(result.get(),spec.width,spec.height)) paint(target,brush);
            for (auto& tile:tiles) {
                if (auto brush=imageBrush(tile.pixels.get(),tile.spec.width,tile.spec.height)) {
                    tile.target.as<Button>().BorderThickness({});
                    paint(tile.target,brush);
                }
            }
            if (library && LibraryOverlay().Visibility()==Visibility::Visible) {
                g.sheetSource={page.scene,-origin.X,-origin.Y,page.width,page.height};
                placeCategoryLens(false);
                paintLibrary();
            }
            if (selectionSurface) {
                g.presetSurface=std::move(selectionSurface);
                g.presetHost=winrt::make_weak(target);
                if (target==JumpContent()) {
                    paintPreset(JumpModeRing());
                    paintPreset(JumpPointRing());
                } else if (target==SkipContent()) {
                    paintPreset(IntroRing());
                    paintPreset(OutroRing());
                } else if (target==SleepContent()) paintPreset(SleepModeRing());
                else paintPreset(target==RateContent() ? RateHighlight():SoundRing());
            }
        }
    } catch (hresult_error const&) {
        // Closing a popup or losing rendering support leaves a solid surface.
    }
}
}
