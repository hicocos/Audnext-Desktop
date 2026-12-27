#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <winrt/Windows.ApplicationModel.DataTransfer.h>
#include <winrt/Windows.Storage.h>
#include <commdlg.h>
#include <filesystem>
#include <fstream>
#include <microsoft.ui.xaml.window.h>
#pragma comment(lib,"Comdlg32.lib")

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;
namespace {
constexpr size_t pageLength=80;
constexpr size_t maxFile=4*1024*1024;

hstring cueTime(int64_t ms) {
    wchar_t text[40]{};
    auto seconds=ms/1000;
    swprintf_s(text,L"%02lld:%02lld:%02lld",seconds/3600,seconds/60%60,seconds%60);
    return hstring(text);
}
bool includes(std::wstring_view text, std::wstring_view query) {
    return query.empty() || FindNLSStringEx(LOCALE_NAME_USER_DEFAULT,FIND_FROMSTART|NORM_IGNORECASE,
        text.data(),static_cast<int>(text.size()),query.data(),static_cast<int>(query.size()),
        nullptr,nullptr,nullptr,0)>=0;
}
}
MainWindow::Result MainWindow::executeCaption(AudReader* reader,Request& job) {
    Result result;
    std::vector<uint8_t> bytes;
    std::string name;
    if (job.command==1) {
        if (job.probe && job.path.empty()) {
            name="示例字幕.srt";
            std::string sample=
                "1\n00:00:00,000 --> 00:00:03,200\n清晨，第一束光越过松林。\n\n"
                "2\n00:00:03,200 --> 00:00:04,950\n听得见远处的海浪，也听得见风。\n\n"
                "3\n00:00:05,000 --> 00:00:06,800\n草叶上还挂着露水。\n\n"
                "4\n00:00:07,000 --> 00:00:08,850\n沿着小路，我们又回到了岸边。\n\n"
                "5\n00:00:08,900 --> 00:00:10,500\n远处一艘小船转过岬角。\n\n"
                "6\n00:00:10,700 --> 00:00:12,900\n潮水渐渐退去，沙滩上留下了一串脚印。\n\n"
                "7\n00:00:13,000 --> 00:00:14,200\n海鸥在头顶盘旋，云影从岩石上滑过，沿着海岸越走越远。\n\n"
                "8\n00:00:14,300 --> 00:00:15,900\n新的一天，就这样开始了。\n";
            bytes.assign(sample.begin(),sample.end());
        } else {
            try {
                auto path=std::filesystem::path(std::move(job.path));
                std::ifstream file(path,std::ios::binary|std::ios::ate);
                if (!file) { result.error="无法打开所选文件"; return result; }
                auto length=static_cast<int64_t>(file.tellg());
                if (length<=0 || length>static_cast<int64_t>(maxFile)) {
                    result.error="请选择不超过 4 MB 的有效字幕文件";
                    return result;
                }
                bytes.resize(static_cast<size_t>(length));
                file.seekg(0);
                if (!file.read(reinterpret_cast<char*>(bytes.data()),length)) {
                    result.error="读取字幕文件失败"; return result;
                }
                name=winrt::to_string(path.filename().wstring());
            } catch (std::exception const&) {
                result.error="无法读取所选文件"; return result;
            } catch (winrt::hresult_error const&) {
                result.error="无法读取文件名"; return result;
            }
        }
    }
    std::unique_ptr<AudCaptions,decltype(&aud_captions_free)> value{
        aud_reader_captions(reader,job.item.c_str(),job.command,job.at,name.c_str(),bytes.data(),
                            static_cast<uint32_t>(bytes.size())),aud_captions_free};
    if (!value) {
        result.error=aud_reader_error(reader);
        result.signedOut=!aud_reader_active(reader);
        return result;
    }
    result.captions=std::make_shared<Transcript>();
    auto& doc=*result.captions;
    auto meta=aud_captions_meta(value.get());
    doc.token=meta.token;
    doc.name=meta.filename;
    doc.origin=meta.origin;
    doc.limit=meta.limit;
    doc.shift=meta.shift;
    doc.track=meta.track;
    doc.tracks=meta.tracks;
    doc.preview=meta.preview!=0;
    doc.lines.reserve(meta.count);
    for (uint32_t i=0;i<meta.count;++i) {
        auto line=aud_captions_cue(value.get(),i);
        doc.lines.push_back({line.text,line.start,line.end,line.index});
    }
    return result;
}

std::wstring MainWindow::chooseLocalFile(bool photo) {
    HWND owner{};
    auto window=get_strong().as<::IWindowNative>();
    if (FAILED(window->get_WindowHandle(&owner))) return {};
    std::vector<wchar_t> path(32768);
    OPENFILENAMEW picker{};
    picker.lStructSize=sizeof(picker);
    picker.hwndOwner=owner;
    picker.lpstrTitle=photo ? L"选择不超过 16 MB 的头像图片" : L"选择不超过 4 MB 的字幕文件";
    picker.lpstrFilter=photo ? L"头像图片 (*.jpg, *.png, *.webp)\0*.jpg;*.jpeg;*.png;*.webp\0" : L"字幕文件 (*.srt, *.vtt, *.lrc)\0*.srt;*.vtt;*.lrc\0";
    picker.lpstrFile=path.data();
    picker.nMaxFile=static_cast<DWORD>(path.size());
    picker.Flags=OFN_DONTADDTORECENT|OFN_NOCHANGEDIR|OFN_FILEMUSTEXIST|OFN_PATHMUSTEXIST|OFN_EXPLORER;
    return GetOpenFileNameW(&picker) ? std::wstring(path.data()) : std::wstring{};
}

std::wstring MainWindow::chooseExport(int64_t page, bool subtitles) {
    HWND owner{};
    if (FAILED(get_strong().as<::IWindowNative>()->get_WindowHandle(&owner))) return {};
    std::vector<wchar_t> path(32768);
    std::wstring name = subtitles ? L"Audnext-校时字幕.srt" : page>0 ? L"Audnext-个人记录-"+std::to_wstring(page)+L".json" : L"Audnext-听书笔记.txt";
    std::copy(name.begin(),name.end(),path.begin());
    OPENFILENAMEW picker{};
    picker.lStructSize=sizeof(picker);
    picker.hwndOwner=owner;
    picker.lpstrTitle=L"导出的内容未加密，请选择安全的位置保存";
    picker.lpstrFilter=subtitles ? L"校时字幕 (*.srt)\0*.srt\0" : page>0 ? L"个人记录 (*.json)\0*.json\0" : L"听书笔记 (*.txt)\0*.txt\0";
    picker.lpstrDefExt=subtitles ? L"srt" : page>0 ? L"json" : L"txt";
    picker.lpstrFile=path.data();
    picker.nMaxFile=static_cast<DWORD>(path.size());
    picker.Flags=OFN_DONTADDTORECENT|OFN_NOCHANGEDIR|OFN_OVERWRITEPROMPT|OFN_PATHMUSTEXIST|OFN_EXPLORER;
    return GetSaveFileNameW(&picker) ? std::wstring(path.data()) : std::wstring{};
}

void MainWindow::pickCaptions() {
    if (!captions_ || busy_) return;
    const auto token=captions_->token;
    auto path=chooseLocalFile(false);
    if (path.empty()) return;
    if (!captions_ || token!=captions_->token) {
        CaptionNote().Text(L"播放内容已变化，请重新选择");
        return;
    }
    loadCaptions(1,0,std::move(path));
}

winrt::fire_and_forget MainWindow::dropCaptions(DragEventArgs args) {
    using namespace Windows::ApplicationModel::DataTransfer;
    auto lifetime=get_strong();
    auto token=std::move(dropToken_);
    dropToken_.clear();
    CueDropHint().Visibility(Visibility::Collapsed);
    args.Handled(true);
    if (token.empty() || !captions_ || captions_->token!=token || !ImportCaptions().IsEnabled()) co_return;
    auto deferral=args.GetDeferral();
    try {
        auto items=co_await args.DataView().GetStorageItemsAsync();
        auto file=items.Size()==1 ? items.GetAt(0).try_as<Windows::Storage::StorageFile>() : nullptr;
        if (room_ || busy_ || !captions_ || token!=captions_->token || !ImportCaptions().IsEnabled() ||
            CaptionPanel().Visibility()!=Visibility::Visible || LibraryOverlay().Visibility()==Visibility::Visible) {
            args.AcceptedOperation(DataPackageOperation::None);
        } else {
            const auto path=file ? std::wstring(file.Path()) : std::wstring{};
            auto ext=std::filesystem::path(path).extension().wstring();
            for (auto& c : ext) if (c>=L'A' && c<=L'Z') c=static_cast<wchar_t>(c+32);
            if (path.empty() || path.starts_with(L"\\\\") || (ext!=L".srt" && ext!=L".vtt" && ext!=L".lrc")) {
                CaptionNote().Text(L"请拖入一份本机 SRT、WebVTT 或 LRC 字幕");
                args.AcceptedOperation(DataPackageOperation::None);
            } else {
                args.AcceptedOperation(DataPackageOperation::Copy);
                loadCaptions(1,0,path);
            }
        }
    } catch (...) {
        if (captions_ && captions_->token==token) CaptionNote().Text(L"无法读取拖入的字幕，请用「导入字幕」选择文件");
    }
    deferral.Complete();
}

void MainWindow::setupCaptions() {
    using namespace Windows::ApplicationModel::DataTransfer;
    CueDropArea().DragEnter([this](auto&&,auto&& args) {
        if (!busy_ && captions_ && ImportCaptions().IsEnabled() && args.DataView().Contains(StandardDataFormats::StorageItems()))
            dropToken_=captions_->token;
    });
    CueDropArea().DragOver([this](auto&&,auto&& args) {
        const bool accept=!busy_ && captions_ && !dropToken_.empty() && captions_->token==dropToken_ &&
                          ImportCaptions().IsEnabled() && !room_;
        args.AcceptedOperation(accept ? DataPackageOperation::Copy : DataPackageOperation::None);
        args.Handled(true);
        CueDropHint().Visibility(accept ? Visibility::Visible : Visibility::Collapsed);
    });
    CueDropArea().DragLeave([this](auto&&,auto&&) {
        dropToken_.clear();
        CueDropHint().Visibility(Visibility::Collapsed);
    });
    CueDropArea().Drop([this](auto&&,auto&& args) { dropCaptions(args); });
    ReadAlong().Click([this](auto&&,auto&&){openCaptions();});
    CloseCaptions().Click([this](auto&&,auto&&){if (!loadingCues_) closeCaptions();});
    ImportCaptions().Click([this](auto&&,auto&&){pickCaptions();});
    UseCaptions().Click([this](auto&&,auto&&){loadCaptions(2);});
    DiscardCaptions().Click([this](auto&&,auto&&){loadCaptions(3);});
    CaptionMode().SelectionChanged([this](auto&&,auto&&) {
        int mode=CaptionMode().SelectedIndex();
        if (!arrangingCues_ && mode>=0 && CaptionPanel().Visibility()==Visibility::Visible) loadCaptions(0,mode);
    });
    RemoveCaptionsFlyout().Opening([this](auto&&,auto&&) {
        removeCaptionToken_=captions_ ? captions_->token : "";
    });
    CancelCaptionRemoval().Click([this](auto&&,auto&&){RemoveCaptionsFlyout().Hide();});
    ConfirmCaptionRemoval().Click([this](auto&&,auto&&){
        RemoveCaptionsFlyout().Hide();
        if (captions_ && captions_->token==removeCaptionToken_) loadCaptions(5);
    });
    watchSearch(CaptionSearch(),[this]{
        if (arrangingCues_) return;
        followingCues_=CaptionSearch().Text().empty();
        filterCaptions();
    });
    CaptionPage().SelectionChanged([this](auto&&,auto&&) {
        int group=CaptionPage().SelectedIndex();
        if (arrangingCues_ || group<0) return;
        followingCues_=false;
        showCaptionPage(static_cast<size_t>(group));
    });
    CaptionSize().SelectionChanged([this](auto&&,auto&&) {
        auto size=CaptionSize().SelectedIndex();
        if (size>=0 && size<4 && static_cast<uint32_t>(size)!=style_.caption) {
            style_.caption=static_cast<uint32_t>(size);
            rememberDisplay(1,style_.caption);
        }
        if (captions_) showCaptionPage(captionPage_);
    });
    CaptionLines().SelectionChanged([this](auto&&,auto&&) {
        if (arrangingCues_) return;
        followingCues_=false;
        captionControls();
    });
    CaptionLines().PointerWheelChanged([this](auto&&,auto&&) {
        followingCues_=false;
        captionControls();
    });
    CaptionLines().DoubleTapped([this](auto&&,auto&&){seekCue();});
    CaptionLines().KeyDown([this](auto&&,auto&& args) {
        if (args.Key()==Windows::System::VirtualKey::Enter && JumpCue().IsEnabled()) {
            args.Handled(true);
            seekCue();
        }
    });
    JumpCue().Click([this](auto&&,auto&&){seekCue();});
    FollowCues().Click([this](auto&&,auto&&){followCues();});
    CueTools().Click([this](auto&&,auto&&){
        if (auto cue=selectedCue()) requestPanel("cue.tools",captions_->token,{},cue->index);
    });
    AlignCue().Click([this](auto&&,auto&&){if (auto cue=selectedCue()) loadCaptions(6,cue->index);});
    EarlierCues().Click([this](auto&&,auto&&){if (captions_) loadCaptions(4,captions_->shift-500);});
    LaterCues().Click([this](auto&&,auto&&){if (captions_) loadCaptions(4,captions_->shift+500);});
    ResetCues().Click([this](auto&&,auto&&){loadCaptions(4);});
}

void MainWindow::openCaptions() {
    if (busy_ || !activePlayer() || !follows_ || album_.key.empty()) return;
    CaptionPanel().Visibility(Visibility::Visible);
    AlbumDirectory().Visibility(Visibility::Collapsed);
    // Leave the header measured to preserve the player layout on return.
    AlbumHeader().Opacity(0);
    AlbumHeader().IsHitTestVisible(false);
    PlayChapter().Visibility(Visibility::Collapsed);
    ChapterActions().Visibility(Visibility::Collapsed);
    loadCaptions(0,-1);
}

void MainWindow::closeCaptions() {
    if (room_) hideRoom();
    arrangingCues_=true;
    CaptionPanel().Visibility(Visibility::Collapsed);
    AlbumHeader().Opacity(1);
    AlbumHeader().IsHitTestVisible(true);
    AlbumDirectory().Visibility(Visibility::Visible);
    PlayChapter().Visibility(Visibility::Visible);
    ChapterActions().Visibility(Visibility::Visible);
    captions_.reset();
    dropToken_.clear();
    CueDropHint().Visibility(Visibility::Collapsed);
    cueLabels_.clear();
    matches_.clear();
    currentCue_=-1;
    CaptionLines().ItemsSource(nullptr);
    CaptionSearch().Text(L"");
    CaptionNote().Text(L"");
    CaptionEmpty().Text(L"");
    arrangingCues_=false;
    loadingCues_=false;
}

void MainWindow::loadCaptions(int op, int64_t value, std::wstring path) {
    if (loadingCues_ || busy_ || !follows_ || !activePlayer() ||
        (!room_ && CaptionPanel().Visibility()!=Visibility::Visible) || (op && !captions_)) return;
    Request job;
    job.action=Action::Captions;
    job.item=op ? captions_->token : album_.key;
    job.command=op;
    job.at=value;
    job.path=std::move(path);
    job.probe=offlineSmoke_;
    if (op==0) {
        captions_.reset();
        arrangingCues_=true;
        CaptionLines().ItemsSource(nullptr);
        CaptionSearch().Text(L"");
        arrangingCues_=false;
        CaptionEmpty().Text(L"");
        currentCue_=-1;
        matches_.clear();
        cueLabels_.clear();
    }
    CaptionNote().Text(L"正在读取本机字幕…");
    loadingCues_=true;
    captionControls();
    busy_=true;
    enqueue(std::move(job));
}

void MainWindow::displayCaptions(Request const& job, Result const& result) {
    loadingCues_=false;
    if (result.signedOut) { showLogin(winrt::to_hstring(result.error)); return; }
    if (!room_ && CaptionPanel().Visibility()!=Visibility::Visible) return;
    if (!result.captions) {
        if (offlineSmoke_) ExitProcess(107);
        CaptionNote().Text(winrt::to_hstring(result.error));
        if (room_) renderRoom(true);
        captionControls();
        return;
    }
    captions_=result.captions;
    auto const& doc=*captions_;
    arrangingCues_=true;
    CaptionMode().SelectedIndex(doc.track ? 1 : 0);
    auto mode=doc.track ? L"第 "+std::to_wstring(doc.track)+L" 轨" : std::wstring(L"整本书");
    std::wstring summary=doc.preview ? L"预览，确认后替换副本  ·  " : L"";
    summary+=mode+L"  ·  ";
    if (doc.lines.empty()) summary+=L"仅在本机保存，不上传到站点";
    else {
        summary+=winrt::to_hstring(doc.name).c_str();
        summary+=L"  ·  "+std::to_wstring(doc.lines.size())+L" 句  ·  校时 "+std::to_wstring(doc.shift)+L" ms";
    }
    CaptionNote().Text(summary);
    if (job.command!=4) {
        CaptionSearch().Text(L"");
        followingCues_=true;
    }
    arrangingCues_=false;
    if (room_) {
        roomManual_=-1;
        renderRoom(true);
        return;
    }
    filterCaptions();
    if (offlineSmoke_ && captionTest_==1 && job.command==0) {
        ++captionTest_;
        loadCaptions(1);
    } else if (offlineSmoke_ && captionTest_==2 && job.command==1) {
        if (!doc.preview || matches_.size()!=8) ExitProcess(108);
        ++captionTest_;
        loadCaptions(2);
    } else if (offlineSmoke_ && captionTest_==3 && job.command==2) {
        if (doc.preview || matches_.size()!=8) ExitProcess(109);
        ++captionTest_;
        snapshot(L"captions");
    }
}

MainWindow::Cue const* MainWindow::selectedCue() {
    auto row=CaptionLines().SelectedIndex();
    auto index=captionPage_*pageLength+static_cast<size_t>(row);
    return row<0 || !captions_ || index>=matches_.size() ? nullptr : &captions_->lines[matches_[index]];
}

void MainWindow::captionControls() {
    bool ready=captions_ && !loadingCues_;
    bool any=ready && !captions_->lines.empty();
    bool preview=captions_ && captions_->preview;
    bool selected=any && selectedCue();
    CloseCaptions().IsEnabled(!loadingCues_);
    ImportCaptions().IsEnabled(ready && !preview);
    CaptionMode().IsEnabled(ready && !preview && captions_->tracks>1);
    CaptionSearch().IsEnabled(any);
    RemoveCaptions().IsEnabled(any && !preview);
    UseCaptions().Visibility(preview ? Visibility::Visible : Visibility::Collapsed);
    DiscardCaptions().Visibility(UseCaptions().Visibility());
    UseCaptions().IsEnabled(ready);
    DiscardCaptions().IsEnabled(ready);
    FollowCues().Content(box_value(hstring(followingCues_ && any ? L"正在跟随" : L"跟随播放")));
    FollowCues().Style(desk::style(any && followingCues_ ? L"PanelSelected" : L"SoftAction"));
    FollowCues().IsEnabled(any);
    JumpCue().IsEnabled(selected && !preview);
    CueTools().IsEnabled(selected && !preview);
    AlignCue().IsEnabled(selected);
    EarlierCues().IsEnabled(any);
    LaterCues().IsEnabled(any);
    ResetCues().IsEnabled(any);
}

void MainWindow::followCues() {
    followingCues_=true;
    if (!CaptionSearch().Text().empty()) CaptionSearch().Text(L"");
    else filterCaptions();
}

void MainWindow::seekCue() {
    if (busy_ || !captions_ || captions_->preview) return;
    auto cue=selectedCue();
    if (!cue) return;
    auto at=cue->start;
    followCues();
    audio(Action::Control,6,at);
}

void MainWindow::filterCaptions() {
    if (!captions_) return;
    arrangingCues_=true;
    auto query=CaptionSearch().Text();
    matches_.clear();
    auto const& lines=captions_->lines;
    for (size_t i=0;i<lines.size();++i) {
        if (query.empty() || includes(winrt::to_hstring(lines[i].text),query)) matches_.push_back(i);
    }
    auto pages=CaptionPage().Items();
    pages.Clear();
    CaptionPage().Visibility(matches_.size()<=pageLength ? Visibility::Collapsed : Visibility::Visible);
    if (matches_.size()>pageLength) {
        for(size_t i=0; i<matches_.size(); i+=pageLength) {
            auto end=(std::min)(i+pageLength,matches_.size());
            pages.Append(box_value(hstring(std::to_wstring(i+1)+L" – "+std::to_wstring(end))));
        }
    }
    CaptionEmpty().Text(lines.empty() ? L"边听边读\n\n拖入一份本机 SRT、WebVTT 或 LRC 文件，或点「导入字幕」。\n每份不超过 4 MB，预览后确认保存。" :
                        matches_.empty() ? L"没有匹配的字幕" : L"");
    currentCue_=-1;
    showCaptionPage(0);
    highlightCue(audio_.position,false);
}

void MainWindow::showCaptionPage(size_t group) {
    if (!captions_) return;
    arrangingCues_=true;
    captionPage_=group;
    if (CaptionPage().Items().Size()>group) CaptionPage().SelectedIndex(static_cast<int>(group));
    auto rows=winrt::single_threaded_observable_vector<Windows::Foundation::IInspectable>();
    cueLabels_.clear();
    constexpr double sizes[]={14,17,20,24};
    auto font=sizes[(std::clamp)(CaptionSize().SelectedIndex(),0,3)];
    size_t start=group*pageLength;
    int selected=-1;
    for (size_t i=start;i<(std::min)(start+pageLength,matches_.size());++i) {
        auto index=matches_[i];
        auto const& cue=captions_->lines[index];
        bool playing=static_cast<int64_t>(index)==currentCue_;
        Grid line;
        ColumnDefinition nameColumn,timeColumn;
        timeColumn.Width({1,GridUnitType::Auto});
        line.ColumnDefinitions().Append(nameColumn);
        line.ColumnDefinitions().Append(timeColumn);
        TextBlock name,time;
        name.Text(winrt::to_hstring(cue.text));
        name.FontWeight({static_cast<uint16_t>(playing ? 600 : 400)});
        name.TextWrapping(TextWrapping::Wrap);
        name.MaxLines(3);
        name.TextTrimming(TextTrimming::CharacterEllipsis);
        name.FontSize(font);
        name.Margin({10,15,16,15});
        name.Opacity(playing ? 1.0 : 0.82);
        cueLabels_.push_back(name);
        time.Text(cueTime(cue.start));
        time.VerticalAlignment(VerticalAlignment::Center);
        time.Opacity(0.72);
        time.FontSize(13);
        Grid::SetColumn(time,1);
        line.Children().Append(name);
        line.Children().Append(time);
        ListViewItem row;
        row.HorizontalContentAlignment(HorizontalAlignment::Stretch);
        row.Content(line);
        ToolTipService::SetToolTip(row,box_value(winrt::to_hstring(cue.text)));
        rows.Append(row);
        if (playing && followingCues_) selected=static_cast<int>(i-start);
    }
    CaptionLines().ItemsSource(rows);
    CaptionLines().SelectedIndex(selected);
    if (rows.Size()) CaptionLines().ScrollIntoView(rows.GetAt(selected<0 ? 0 : selected));
    arrangingCues_=false;
    captionControls();
}

void MainWindow::highlightCue(int64_t at,bool detectTrack) {
    if (!captions_ || loadingCues_ || (!room_ && CaptionPanel().Visibility()!=Visibility::Visible)) return;
    if (captions_->track && detectTrack && (at<captions_->origin || at>=captions_->limit)) {
        loadCaptions(0,1);
        return;
    }
    if (room_) return;
    auto const& lines=captions_->lines;
    auto it=std::upper_bound(lines.begin(),lines.end(),at,[](int64_t pos,Cue const& c){return pos<c.start;});
    int64_t active=it!=lines.begin() && at<(it-1)->end ? (it-lines.begin())-1 : -1;
    if (active==currentCue_) return;
    auto mark=[&](int64_t index,bool on) {
        if (index<0) return;
        auto row=std::lower_bound(matches_.begin(),matches_.end(),static_cast<size_t>(index));
        if (row==matches_.end() || *row!=static_cast<size_t>(index)) return;
        size_t n=static_cast<size_t>(row-matches_.begin());
        if (n/pageLength!=captionPage_) {
            if (on && followingCues_) showCaptionPage(n/pageLength);
            return;
        }
        auto i=static_cast<uint32_t>(n%pageLength);
        if (i>=cueLabels_.size()) return;
        cueLabels_[i].Opacity(on ? 1.0 : 0.82);
        cueLabels_[i].FontWeight({static_cast<uint16_t>(on ? 600 : 400)});
        if (on && followingCues_) {
            arrangingCues_=true;
            CaptionLines().SelectedIndex(i);
            CaptionLines().ScrollIntoView(CaptionLines().Items().GetAt(i));
            arrangingCues_=false;
            captionControls();
        }
    };
    mark(currentCue_,false);
    currentCue_=active;
    mark(active,true);
}
}
