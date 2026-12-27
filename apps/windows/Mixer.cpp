#include "pch.h"
#include "MainWindow.xaml.h"
#include <winrt/Microsoft.UI.Xaml.Automation.h>
#include <winrt/Microsoft.UI.Input.h>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
namespace {
constexpr uint32_t passes[] = {2,3,5,10,0};
hstring exactTime(int64_t at) {
    wchar_t value[40]{};
    auto s = at / 1000;
    swprintf_s(value,L"%02lld:%02lld:%02lld.%03lld", s/3600, s/60%60, s%60, at%1000);
    return hstring(value);
}
}

hstring MainWindow::repeatLabel() const {
    if (!repeat_.current) return {};
    auto current = std::to_wstring(repeat_.current);
    return hstring(repeat_.count ? L"复听 " + current + L"/" + std::to_wstring(repeat_.count) :
                   L"循环 · 第 " + current + L" 遍");
}

void MainWindow::showMixer(AudVolume v, AudRepeat r) {
    volume_ = v;
    repeat_ = r;
    bool mute = v.muted || v.percent == 0;
    auto icon = v.disconnected ? L"\uE7BA" : mute ? L"\uE74F" : v.percent > 60 ? L"\uE767" : L"\uE993";
    VolumeGlyph().Glyph(icon);
    NowVolumeGlyph().Glyph(icon);
    if (compact_ && singleLine_) miniVolumeHint();
    auto info = v.disconnected ? std::wstring(L"输出设备已断开，播放已暂停") :
        L"音量 " + std::to_wstring(v.percent) + L"%" + (mute ? L"  ·  已静音" : L"");
    auto hint = box_value(hstring(info + L"  ·  滚轮调节，右键静音"));
    ToolTipService::SetToolTip(VolumeButton(),hint);
    ToolTipService::SetToolTip(NowVolume(),hint);
    if (!volumeTask_.IsRunning()) {
        updateCounter(false,v.percent,VolumeOptions().IsOpen());
        VolumeValue().Text(v.disconnected ? L"输出设备已断开，播放已暂停" :
                           mute ? L"已静音":L"仅调节 Audnext，不改变系统音量。");
    }
    VolumeMute().Content(box_value(hstring(mute ? L"取消静音" : L"静音")));
    ToolTipService::SetToolTip(RepeatButton(),box_value(r.current ? repeatLabel() : hstring(L"片段复听")));
    CancelRepeat().IsEnabled(r.current > 0);
    if (r.upper <= r.lower && RepeatOptions().IsOpen()) RepeatOptions().Hide();
}

void MainWindow::setVolume(uint32_t percent, bool muted) {
    if (demo_ || LoginView().Visibility() == Visibility::Visible) return;
    Request job;
    job.action = Action::Volume;
    job.index = percent;
    job.save = muted;
    enqueue(std::move(job));
}

// The folded key opens the tool panel on click. Its other gestures
// share the pending value and debounced write of the volume control.
void MainWindow::miniVolumeHint() {
    const bool folded=compact_ && singleLine_;
    const bool preview=folded && NowVolumePreviewText().Visibility()==Visibility::Visible;
    const bool muted=volume_.muted || !volume_.percent;
    MiniSettingsGlyph().Visibility(preview ? Visibility::Collapsed:Visibility::Visible);
    MiniVolumeText().Visibility(preview ? Visibility::Visible:Visibility::Collapsed);
    MiniMuted().Visibility(folded && muted && !preview ? Visibility::Visible:Visibility::Collapsed);
    if (preview && MiniVolumeText().Text()!=NowVolumePreviewText().Text())
        MiniVolumeText().Text(NowVolumePreviewText().Text());
    hstring status;
    if (folded) {
        status=preview ? MiniVolumeText().Text():muted ? hstring(L"已静音"):winrt::to_hstring(volume_.percent)+L"%";
        auto hint=L"播放工具 · 音量 "+status+L" · 滚轮调音量，右键静音";
        if (unbox_value_or<hstring>(ToolTipService::GetToolTip(MiniSettings()),hstring{})!=hint)
            ToolTipService::SetToolTip(MiniSettings(),box_value(hint));
    }
    Automation::AutomationProperties::SetItemStatus(MiniSettings(),status);
}

void MainWindow::previewVolume(int percent) {
    volumePreview_.Stop();
    for (auto const& glyph : {VolumeGlyph(),NowVolumeGlyph()})
        glyph.Visibility(percent<0 ? Visibility::Visible : Visibility::Collapsed);
    for (auto const& label : {VolumePreviewText(),NowVolumePreviewText()}) {
        label.Visibility(percent<0 ? Visibility::Collapsed : Visibility::Visible);
        label.Text(percent<0 ? hstring{} : hstring(std::to_wstring(percent)+L"%"));
    }
    miniVolumeHint();
    if (percent>=0) volumePreview_.Start();
    else volumeWheel_=0;
}

void MainWindow::toggleMute() {
    bool pending=volumeTask_.IsRunning() || volumePreview_.IsRunning();
    auto percent=pending ? static_cast<uint32_t>(VolumeLevel().Value()) : volume_.percent;
    volumeTask_.Stop();
    previewVolume(-1);
    bool mute=(pending || !volume_.muted) && percent>0;
    if (!percent) percent=50;
    adjustingVolume_=true;
    VolumeLevel().Value(percent);
    adjustingVolume_=false;
    setVolume(percent,mute);
}

void MainWindow::setRepeat(bool cancel) {
    if (busy_ || !follows_ || !activePlayer()) return;
    Request job;
    job.action = Action::Repeat;
    job.at = job.end = -1;
    if (!cancel) {
        auto index = RepeatTimes().SelectedIndex();
        if (index < 0 || static_cast<size_t>(index) >= std::size(passes)) return;
        job.at = aud_parse_timestamp(winrt::to_string(RepeatStart().Text()).c_str());
        job.end = aud_parse_timestamp(winrt::to_string(RepeatEnd().Text()).c_str());
        if (job.at < 0 || job.end <= job.at) {
            RepeatNote().Text(L"请输入有效的起点和终点");
            return;
        }
        job.index = passes[index];
    }
    scrub_.Stop();
    clearPreview();
    busy_ = true;
    enqueue(std::move(job));
}

void MainWindow::selectInterval(int64_t start, int64_t end) {
    RepeatStart().Text(exactTime(start));
    RepeatEnd().Text(exactTime(end));
}

void MainWindow::setupMixer() {
    volumeTask_ = Root().DispatcherQueue().CreateTimer();
    volumeTask_.Interval(std::chrono::milliseconds(120));
    volumeTask_.IsRepeating(false);
    volumeTask_.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self = weak.get()) self->setVolume(static_cast<uint32_t>(self->VolumeLevel().Value()),false);
    });
    volumePreview_=Root().DispatcherQueue().CreateTimer();
    volumePreview_.Interval(std::chrono::milliseconds(950));
    volumePreview_.IsRepeating(false);
    volumePreview_.Tick([weak=get_weak()](auto&&,auto&&) {
        if (auto self=weak.get()) self->previewVolume(-1);
    });
    for (auto const& button : {VolumeButton(),NowVolume(),MiniSettings()}) {
        const bool tool=button==MiniSettings();
        button.RightTapped([this,tool](auto&&,auto&& args){
            if (tool && (!singleLine_ || !compact_ || !activePlayer())) return;
            args.Handled(true);
            toggleMute();
        });
        button.PointerWheelChanged([this,tool](auto&&,auto&& args){
            if (tool && (!singleLine_ || !compact_ || !activePlayer())) return;
            const auto props=args.GetCurrentPoint(Root()).Properties();
            if (props.IsHorizontalMouseWheel()) return;
            args.Handled(true);
            volumeWheel_+=props.MouseWheelDelta();
            const int steps=volumeWheel_/WHEEL_DELTA;
            volumeWheel_%=WHEEL_DELTA;
            if (steps==0) return;
            // Start quietly when turning the volume up from mute.
            const auto base=volumeTask_.IsRunning() || volumePreview_.IsRunning()
                ? static_cast<int>(VolumeLevel().Value()) : volume_.muted ? 0 : static_cast<int>(volume_.percent);
            const auto value=(std::clamp)(base+steps*5,0,100);
            if (base==value && volume_.muted) return;
            adjustingVolume_=true;
            VolumeLevel().Value(value);
            adjustingVolume_=false;
            previewVolume(value);
            if (value!=base) {
                volumeTask_.Stop();
                volumeTask_.Start();
            }
        });
    }
    NowVolume().Click([this](auto&&,auto&&) { VolumeOptions().ShowAt(NowVolume()); });
    VolumeOptions().Opening([this](auto&&,auto&&) {
        adjustingVolume_ = true;
        if (!volumeTask_.IsRunning() && !volumePreview_.IsRunning()) VolumeLevel().Value(volume_.percent);
        adjustingVolume_ = false;
    });
    VolumeOptions().Opened([this](auto&&,auto&&) {
        updateCounter(false,static_cast<uint32_t>(VolumeLevel().Value()),false);
    });
    VolumeLevel().ValueChanged([this](auto&&,auto&&) {
        if (adjustingVolume_) return;
        updateCounter(false,static_cast<uint32_t>(VolumeLevel().Value()));
        VolumeValue().Text(VolumeLevel().Value()==0 ? L"已静音":L"仅调节 Audnext，不改变系统音量。");
        volumeTask_.Stop();
        volumeTask_.Start();
    });
    VolumeMute().Click([this](auto&&,auto&&) { toggleMute(); });
    ChangeOutput().Click([this](auto&&,auto&&) {
        VolumeOptions().Hide();
        openSettings("output");
    });
    RepeatOptions().Opening([this](auto&&,auto&&) {
        auto r = repeat_;
        selectInterval(r.current ? r.start : r.chapter_start, r.current ? r.end : r.chapter_end);
        int index = 0;
        for (size_t i=0; r.current && i<std::size(passes); ++i)
            if (r.count == passes[i]) index = static_cast<int>(i);
        RepeatTimes().SelectedIndex(index);
        RepeatNote().Text(sleep_.mode == 2 ? L"开始复听将取消按章定时。" :
                          L"输入秒数或时:分:秒，至少 2 秒。最后一遍从终点继续播放。");
    });
    RepeatChapter().Click([this](auto&&,auto&&) { selectInterval(repeat_.chapter_start, repeat_.chapter_end); });
    RepeatRecent().Click([this](auto&&,auto&&) {
        auto end = (std::min)(repeat_.upper,(std::max)(audio_.position,repeat_.lower+2000));
        selectInterval((std::max)(repeat_.lower,end-30000),end);
    });
    HereA().Click([this](auto&&,auto&&) { RepeatStart().Text(exactTime(audio_.position)); });
    HereB().Click([this](auto&&,auto&&) { RepeatEnd().Text(exactTime(audio_.position)); });
    BeginRepeat().Click([this](auto&&,auto&&) { setRepeat(false); });
    CancelRepeat().Click([this](auto&&,auto&&) { setRepeat(true); });
}
}
