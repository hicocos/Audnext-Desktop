#include "pch.h"
#include "MainWindow.xaml.h"
#include <microsoft.ui.xaml.window.h>
#include <SystemMediaTransportControlsInterop.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
using namespace Microsoft::UI::Windowing;

namespace {
std::wstring displayTime(int64_t ms) {
    auto s = (std::max)(int64_t{0}, ms) / 1000;
    auto part = [](int64_t v) { return (v < 10 ? L"0" : L"") + std::to_wstring(v); };
    return part(s / 3600) + L":" + part(s / 60 % 60) + L":" + part(s % 60);
}
}

bool MainWindow::activePlayer() const {
    return audio_.state >= 1 && audio_.state <= 3;
}

void MainWindow::setupShortcuts() {
    using Key = Windows::System::VirtualKey;
    using Mod = Windows::System::VirtualKeyModifiers;
    for (Key key : {Key::F1,Key::F,Key::J,Key::L,Key::B,Key::P,Key::V,Key::R,Key::M,
                    Key::Left,Key::Right,Key::Up,Key::Down}) {
        Microsoft::UI::Xaml::Input::KeyboardAccelerator binding;
        binding.Key(key);
        auto simple = key==Key::F || key==Key::J || key==Key::L || key==Key::B || key==Key::P;
        if (key!=Key::F1) binding.Modifiers(simple ? Mod::Control : (Mod::Control | Mod::Menu));
        binding.Invoked([weak=get_weak(), key](auto&&,auto&& args){
            if (auto self = weak.get(); self && self->shortcut(key)) args.Handled(true);
        });
        Root().KeyboardAccelerators().Append(binding);
    }
}

bool MainWindow::shortcut(Windows::System::VirtualKey key) {
    using Key = Windows::System::VirtualKey;
    if (busy_ || LibraryOverlay().Visibility()==Visibility::Visible) return false;
    const bool login = LoginView().Visibility()==Visibility::Visible;
    if (key==Key::F1 && !compact_) {
        requestPanel(login || demo_ ? "about.start" : "about.help");
        return true;
    }
    if (login) return false;
    const bool album = !compact_ && AlbumView().Visibility()==Visibility::Visible;
    switch (key) {
    case Key::F:
        if (compact_) return false;
        if (CaptionPanel().Visibility() == Visibility::Visible) { CaptionSearch().Focus(FocusState::Keyboard); CaptionSearch().SelectAll(); }
        else if (album) { ChapterQuery().Focus(FocusState::Keyboard); ChapterQuery().SelectAll(); }
        else { SearchBox().Focus(FocusState::Keyboard); SearchBox().SelectAll(); }
        return true;
    case Key::B:
        if (!album || Bookmarks().Visibility()!=Visibility::Visible) return false;
        requestPanel("marks");
        return true;
    case Key::J:
        if (!album || !JumpTime().IsEnabled()) return false;
        JumpOptions().ShowAt(JumpTime());
        return true;
    case Key::V:
        if (album) VolumeOptions().ShowAt(VolumeButton());
        else if (activePlayer()) VolumeOptions().ShowAt(NowVolume());
        else return false;
        return true;
    case Key::P:
        if (activePlayer()) audio(Action::Control,audio_.state==3 ? 2 : 1);
        else if (album && playable()) audio(Action::Play,0,-1);
        else return false;
        return true;
    default: break;
    }
    if (!activePlayer()) return false;
    switch (key) {
    case Key::Left: skipSeconds(-1); break;
    case Key::Right: skipSeconds(1); break;
    case Key::Up: audio(Action::Control,4); break;
    case Key::Down: audio(Action::Control,5); break;
    case Key::M: setCompact(!compact_); break;
    case Key::L:
        if (!album || !follows_) return false;
        if (CaptionPanel().Visibility() == Visibility::Visible) followCues();
        else showChapter(highlighted_,true);
        break;
    case Key::R:
        if (!album || !follows_) return false;
        RepeatOptions().ShowAt(RepeatButton());
        break;
    default: return false;
    }
    return true;
}

void MainWindow::setupTransport() {
    for (auto label : {L"0.5×", L"0.75×", L"1×", L"1.25×", L"1.5×", L"1.75×", L"2×", L"2.25×", L"2.5×", L"2.75×", L"3×"}) {
        NowSpeed().Items().Append(winrt::box_value(hstring(label)));
    }
    NowSpeed().SelectedIndex(2);
    NowSpeed().SelectionChanged([this](auto&&,auto&&) {
        auto index = NowSpeed().SelectedIndex();
        if (!selectingSpeed_ && activePlayer() && index >= 0) changeProgress(Action::Speed, 50 + index * 25);
    });
    NowSeek().ValueChanged([this](auto&&,auto&&) {
        if (moving_ || busy_ || !activePlayer() || TransportBar().Visibility() != Visibility::Visible) return;
        scrubbingBar_ = true;
        scrub_.Stop();
        scrub_.Start();
    });
    NowToggle().Click([this](auto&&,auto&&) { audio(Action::Control, audio_.state == 3 ? 2 : 1); });
    NowRewind().Click([this](auto&&,auto&&) { skipSeconds(-1); });
    NowForward().Click([this](auto&&,auto&&) { skipSeconds(1); });
    NowStop().Click([this](auto&&,auto&&) { audio(Action::Control, 0); });
    NowMini().Click([this](auto&&,auto&&) { setCompact(true); });
    MiniButton().Click([this](auto&&,auto&&) { setCompact(true); });
    PinMini().Click([this](auto&&,auto&&) {
        pinned_ = PinMini().IsChecked().Value();
        AppWindow().Presenter().as<OverlappedPresenter>().IsAlwaysOnTop(pinned_);
    });
    ExpandPlayer().Click([this](auto&&,auto&&) { expandPlayer(); });
    NowTitle().Tapped([this](auto&&,auto&&) { expandPlayer(); });
    NowCover().Tapped([this](auto&&,auto&&) { expandPlayer(); });
    AppWindow().Closing([weak = get_weak()](auto&&,auto&& args) {
        if (auto self = weak.get(); self && self->activePlayer() && !self->compact_ && !self->leavingTest_) {
            args.Cancel(true);
            self->setCompact(true);
        }
    });
}

// The mini player uses the same window, worker and transport controls. Switching
// presenters must never create another device, output stream or playback branch.
void MainWindow::setCompact(bool value) {
    if (value == compact_ || (value && !activePlayer())) return;
    auto window = AppWindow();
    auto presenter = window.Presenter().as<OverlappedPresenter>();
    compact_ = value;
    if (value) {
        maximized_ = presenter.State() == OverlappedPresenterState::Maximized;
        if (presenter.State() != OverlappedPresenterState::Restored) presenter.Restore();
        auto point = window.Position();
        auto size = window.Size();
        normalBounds_ = {point.X, point.Y, size.Width, size.Height};
        auto area = DisplayArea::GetFromWindowId(window.Id(), DisplayAreaFallback::Primary).WorkArea();
        double scale = Root().XamlRoot().RasterizationScale();
        int w = (std::min)(area.Width, static_cast<int32_t>(552 * scale));
        int h = (std::min)(area.Height, static_cast<int32_t>(244 * scale));
        auto x = hasPosition_ ? miniPosition_.X : area.X + area.Width - w - 18;
        auto y = hasPosition_ ? miniPosition_.Y : area.Y + area.Height - h - 18;
        x = (std::clamp)(x, area.X, area.X + area.Width - w);
        y = (std::clamp)(y, area.Y, area.Y + area.Height - h);
        Workspace().Visibility(Visibility::Collapsed);
        Grid::SetRow(TransportBar(), 0);
        Grid::SetColumn(TransportActions(), 0);
        Grid::SetRow(TransportActions(), 2);
        Grid::SetRowSpan(TransportActions(), 1);
        Grid::SetColumnSpan(TransportActions(), 2);
        Grid::SetColumnSpan(NowDetails(), 2);
        Grid::SetColumnSpan(NowSeek(), 2);
        TransportGrid().ColumnSpacing(0);
        NowMini().Visibility(Visibility::Collapsed);
        PinMini().Visibility(Visibility::Visible);
        PinMini().IsChecked(pinned_);
        presenter.IsMaximizable(false);
        window.MoveAndResize({x,y,w,h});
        presenter.IsResizable(false);
        presenter.IsAlwaysOnTop(pinned_);
        Title(L"Audnext  ·  迷你播放器");
    } else {
        if (presenter.State() != OverlappedPresenterState::Minimized) {
            miniPosition_ = window.Position();
            hasPosition_ = true;
        }
        presenter.IsAlwaysOnTop(false);
        presenter.IsResizable(true);
        presenter.IsMaximizable(true);
        window.MoveAndResize(normalBounds_);
        if (maximized_) presenter.Maximize();
        Workspace().Visibility(Visibility::Visible);
        Grid::SetRow(TransportBar(), 1);
        Grid::SetColumnSpan(TransportActions(), 1);
        Grid::SetColumn(TransportActions(), 1);
        Grid::SetRow(TransportActions(), 0);
        Grid::SetRowSpan(TransportActions(), 2);
        Grid::SetColumnSpan(NowDetails(), 1);
        Grid::SetColumnSpan(NowSeek(), 1);
        TransportGrid().ColumnSpacing(18);
        NowMini().Visibility(Visibility::Visible);
        PinMini().Visibility(Visibility::Collapsed);
        Title(L"Audnext");
    }
    renderTransport();
}

void MainWindow::expandPlayer() {
    if (busy_ || !activePlayer()) return;
    if (compact_) setCompact(false);
    if (follows_ && AlbumView().Visibility() == Visibility::Visible) return;
    Request job;
    job.action = Action::Reopen;
    busy_ = true;
    enqueue(std::move(job));
}

void MainWindow::seekNow(int64_t at) {
    if (!activePlayer() || audio_.duration < 1) return;
    audio(Action::Control, 3, (std::clamp)(at, int64_t{0}, audio_.duration - 1));
}

void MainWindow::skipSeconds(int direction) {
    auto target = audio_.position + int64_t{1000} * jumpSeconds_ * direction;
    if (queue_.track && repeat_.upper > repeat_.lower)
        target = (std::clamp)(target,repeat_.lower,repeat_.upper-1);
    seekNow(target);
}

void MainWindow::clearTransport() {
    if (compact_) setCompact(false);
    timer_.Stop();
    scrub_.Stop();
    audio_ = {};
    queue_ = {};
    sleep_ = {};
    heart_ = {};
    updateHeart();
    releaseMediaKeys();
    playing_ = {};
    follows_ = false;
    NowCover().Source(nullptr);
    NowTitle().Text(L"");
    NowChapter().Text(L"");
    NowTime().Text(L"");
    TransportBar().Visibility(Visibility::Collapsed);
}

void MainWindow::renderTransport() {
    auto active = activePlayer();
    updateMediaKeys();
    if (!active && compact_) { setCompact(false); return; }
    auto show = active && (compact_ || !follows_ || AlbumView().Visibility() != Visibility::Visible);
    TransportBar().Visibility(show ? Visibility::Visible : Visibility::Collapsed);
    if (active && !timer_.IsRunning()) timer_.Start();
    else if (!active) timer_.Stop();
    if (!show) return;
    NowTitle().Text(winrt::to_hstring(playing_.title));
    auto label = audio_.state == 3 ? L"已暂停" : audio_.state == 1 ? L"缓冲中" : L"正在播放";
    auto next = std::upper_bound(playing_.chapters.begin(), playing_.chapters.end(), audio_.position,
        [](int64_t pos, Chapter const& chapter) { return pos < chapter.offset; });
    if (next == playing_.chapters.begin()) NowChapter().Text(label);
    else NowChapter().Text(hstring(label) + L"  ·  " + winrt::to_hstring((next - 1)->name));
    if (queue_.total) NowChapter().Text(hstring(L"队列 " + std::to_wstring(queue_.number) + L"/" + std::to_wstring(queue_.total)) + L"  ·  " + NowChapter().Text());
    if (sleep_.mode) NowChapter().Text(sleepLabel() + L"  ·  " + NowChapter().Text());
    if (repeat_.current) NowChapter().Text(repeatLabel() + L"  ·  " + NowChapter().Text());
    if (substituted_) NowChapter().Text(hstring(L"已转本机  ·  ")+NowChapter().Text());
    if (volume_.disconnected) NowChapter().Text(L"音频设备已断开，请选择输出设备");
    NowTime().Text(displayTime(audio_.position) + L" / " + displayTime(audio_.duration));
    NowToggle().Content(winrt::box_value(hstring(audio_.state == 3 ? L"继续" : L"暂停")));
    if (!scrub_.IsRunning()) {
        moving_ = true;
        NowSeek().Maximum(static_cast<double>((std::max)(audio_.duration, int64_t{1})));
        NowSeek().Value(static_cast<double>(audio_.position));
        moving_ = false;
    }
}

void MainWindow::remote(Windows::Media::SystemMediaTransportControlsButton button) {
    using Button = Windows::Media::SystemMediaTransportControlsButton;
    if (!activePlayer() || busy_) return;
    switch (button) {
    case Button::Play:
        if (audio_.state == 3) audio(Action::Control, 2);
        break;
    case Button::Pause:
        if (audio_.state != 3) audio(Action::Control, 1);
        break;
    case Button::Stop: audio(Action::Control, 0); break;
    case Button::Previous: audio(Action::Control, 4); break;
    case Button::Next: audio(Action::Control, 5); break;
    case Button::Rewind: skipSeconds(-1); break;
    case Button::FastForward: skipSeconds(1); break;
    default: break;
    }
}

void MainWindow::releaseMediaKeys() {
    if (mediaKeys_) {
        try {
            mediaKeys_.ButtonPressed(mediaToken_);
            mediaKeys_.PlaybackStatus(Windows::Media::MediaPlaybackStatus::Stopped);
            mediaKeys_.IsEnabled(false);
        } catch (winrt::hresult_error const&) {}
        mediaKeys_ = nullptr;
    }
    mediaState_ = 0;
    mediaChapter_ = -2;
    mediaAlbum_.clear();
    ++metadataVersion_;
}

winrt::fire_and_forget MainWindow::publishArtwork(std::vector<uint8_t> data, uint64_t version) {
    auto lifetime=get_strong();
    try {
        using namespace Windows::Storage::Streams;
        InMemoryRandomAccessStream memory;
        DataWriter writer{memory};
        writer.WriteBytes(data);
        co_await writer.StoreAsync();
        writer.DetachStream();
        memory.Seek(0);
        if (!mediaKeys_ || !publicMetadata_ || version != metadataVersion_) co_return;
        auto display=mediaKeys_.DisplayUpdater();
        display.Thumbnail(RandomAccessStreamReference::CreateFromStream(memory));
        display.Update();
    } catch (winrt::hresult_error const&) {}
}

void MainWindow::updateMediaKeys() {
    using namespace Windows::Media;
    if (!activePlayer()) { releaseMediaKeys(); return; }
    int chapter=-1;
    if (publicMetadata_) {
        auto next=std::upper_bound(playing_.chapters.begin(),playing_.chapters.end(),audio_.position,
            [](int64_t at, Chapter const& c){ return at<c.offset; });
        chapter=static_cast<int>(next-playing_.chapters.begin())-1;
    }
    if (mediaState_ == -1 || (mediaState_ == audio_.state && mediaChapter_ == chapter && mediaAlbum_ == playing_.title)) return;
    try {
        if (!mediaKeys_) {
            HWND handle{};
            auto native = get_strong().as<::IWindowNative>();
            winrt::check_hresult(native->get_WindowHandle(&handle));
            auto interop = winrt::get_activation_factory<SystemMediaTransportControls, ::ISystemMediaTransportControlsInterop>();
            winrt::check_hresult(interop->GetForWindow(handle, winrt::guid_of<SystemMediaTransportControls>(),
                                                       winrt::put_abi(mediaKeys_)));
            auto queue = Root().DispatcherQueue();
            mediaToken_ = mediaKeys_.ButtonPressed([weak = get_weak(), queue](auto&&, auto&& args) {
                queue.TryEnqueue([weak, key = args.Button()] {
                    if (auto self = weak.get()) self->remote(key);
                });
            });
            mediaKeys_.IsPlayEnabled(true);
            mediaKeys_.IsPauseEnabled(true);
            mediaKeys_.IsStopEnabled(true);
            mediaKeys_.IsPreviousEnabled(true);
            mediaKeys_.IsNextEnabled(true);
            mediaKeys_.IsRewindEnabled(true);
            mediaKeys_.IsFastForwardEnabled(true);
            mediaKeys_.IsEnabled(true);
        }
        if (mediaChapter_ != chapter || mediaAlbum_ != playing_.title) {
            auto display = mediaKeys_.DisplayUpdater();
            bool changed = mediaAlbum_ != playing_.title || mediaChapter_ == -2;
            if (changed) { ++metadataVersion_; display.ClearAll(); }
            display.Type(MediaPlaybackType::Music);
            auto music=display.MusicProperties();
            if (publicMetadata_) {
                music.Title(winrt::to_hstring(chapter >= 0 ? playing_.chapters[chapter].name : playing_.title));
                music.AlbumTitle(winrt::to_hstring(playing_.title));
                music.Artist(winrt::to_hstring(playing_.credits));
            } else music.Title(L"Audnext");
            display.Update();
            if (changed && publicMetadata_ && !playing_.artwork.empty()) publishArtwork(playing_.artwork, metadataVersion_);
            mediaChapter_=chapter;
            mediaAlbum_=playing_.title;
        }
        mediaKeys_.PlaybackStatus(audio_.state == 3 ? MediaPlaybackStatus::Paused :
            audio_.state == 1 ? MediaPlaybackStatus::Changing : MediaPlaybackStatus::Playing);
        mediaState_ = audio_.state;
    } catch (winrt::hresult_error const&) {
        // Some remote desktops have no transport control service.
        releaseMediaKeys();
        mediaState_ = -1;
    }
}
}
