#include "pch.h"
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>
#include <winrt/Microsoft.UI.Xaml.Shapes.h>
#include <winrt/Microsoft.UI.Xaml.Documents.h>
#include "MainWindow.xaml.h"
#include "Interface.h"
#include <cmath>
#include <cstring>

namespace winrt::Audnext::implementation {
using namespace Microsoft::UI::Xaml;
using namespace Microsoft::UI::Xaml::Controls;

namespace {
std::wstring timestamp(int64_t ms) {
    auto seconds = ms > 0 ? ms / 1000 : 0;
    auto part = [](int64_t v) { return (v < 10 ? L"0" : L"") + std::to_wstring(v); };
    return part(seconds / 3600) + L":" + part(seconds / 60 % 60) + L":" + part(seconds % 60);
}

// Retain one native, selectable document. Very long line-oriented
// descriptions keep the remaining text in one run to bound UI objects.
void renderNotes(RichTextBlock const& body,std::string const& description) {
    auto blocks=body.Blocks();
    blocks.Clear();
    size_t from=0;
    for (;;) {
        const auto end=blocks.Size()<255 ? description.find('\n',from):std::string::npos;
        Documents::Paragraph paragraph;
        Documents::Run text;
        text.Text(description.empty() ? hstring(L"暂无简介"):winrt::to_hstring(description.substr(from,end-from)));
        paragraph.Inlines().Append(text);
        if (end!=std::string::npos) paragraph.Margin({0,0,0,9});
        blocks.Append(paragraph);
        if (end==std::string::npos) break;
        from=end+1;
    }
}

std::vector<uint8_t> copyImage(const AudImage* source) {
    auto bytes = aud_image_bytes(source);
    if (!bytes) return {};
    return {bytes, bytes + aud_image_size(source)};
}
}

winrt::fire_and_forget MainWindow::showImage(Image image, std::vector<uint8_t> bytes, bool upgrade) {
    // A new Image belongs to each shelf row. A delayed decode cannot replace
    // another book's thumbnail even if the user opens another page.
    try {
        // Bind the source before yielding. A later selection can clear it or
        // replace it while the stream is written without a stale reassignment.
        Microsoft::UI::Xaml::Media::Imaging::BitmapImage bitmap;
        // A density upgrade can continue showing the authorized small
        // image. Never overwrite a new source assigned while decoding it.
        const auto previous=upgrade ? image.Source():nullptr;
        if (!previous) image.Source(bitmap);
        Windows::Storage::Streams::InMemoryRandomAccessStream memory;
        Windows::Storage::Streams::DataWriter writer{memory};
        writer.WriteBytes(bytes);
        co_await writer.StoreAsync();
        writer.DetachStream();
        memory.Seek(0);
        co_await bitmap.SetSourceAsync(memory);
        if (previous && image.Source()==previous) image.Source(bitmap);
    } catch (winrt::hresult_error const&) {
        // Covers are optional. A missing image must not block album playback.
    }
}

void MainWindow::loadCover(uint32_t row, uint64_t serial) {
    if (serial != serial_ || row >= rows_.size() || row >= covers_.size() || (people_ && !rows_[row].portrait)) return;
    if (covers_[row].Source()) {
        paintSleeve(row);
        if (currentSection()!=AUD_CATALOG || !grid_ || row>=actions_.size() || actions_[row].largeCover) return;
    }
    Request job;
    job.action = Action::Thumbnail;
    job.section = static_cast<uint32_t>(currentSection());
    job.coverRank=coverRank(row);
    job.serial = serial;
    job.index = row;
    job.item = rows_[row].id;
    for (auto const& cached:featureImages_) {
        if (people_ || cached.id!=job.item) continue;
        setSleeve(row,cached.png);
        covers_[row].Source(cached.image);
        paintSleeve(row);
        if (row<placeholders_.size()) placeholders_[row].Visibility(Visibility::Collapsed);
        return;
    }
    {
        std::lock_guard lock{mutex_};
        if (std::any_of(coversPending_.begin(), coversPending_.end(), [&](auto const& old) {
            return old.serial == serial && old.item == job.item;
        })) return;
        coversPending_.push_back(std::move(job));
    }
    changed_.notify_one();
}

namespace {
// A book without artwork gets a stable spine and title in both native clients.
Grid bookplate(std::string const& id, hstring const& title, bool tile,double bannerWidth=0,
               Media::ImageBrush const& paper=nullptr,double width=124) {
    using Microsoft::UI::Xaml::Media::SolidColorBrush;
    const Windows::UI::Color palette[] {
        {255,27,96,101}, {255,82,74,123}, {255,48,83,124},
        {255,133,75,65}, {255,53,94,85}, {255,116,71,99}
    };
    uint32_t hash=2166136261u;
    for (unsigned char ch : id) hash=(hash^ch)*16777619u;
    Grid plate;
    if (paper) plate.Background(paper);
    else {
        plate.Background(SolidColorBrush(palette[hash%6]));
        Border spine;
        spine.Width(tile ? 8 : 4);
        spine.HorizontalAlignment(HorizontalAlignment::Left);
        spine.Background(SolidColorBrush(Windows::UI::Color{36,0,0,0}));
        plate.Children().Append(spine);
    }
    SolidColorBrush ink{Windows::UI::Color{242,255,255,255}};
    if (tile) {
        TextBlock label;
        label.Margin(bannerWidth>0 ? Thickness{13,10,8,23}:Thickness{14,std::max(37.,std::round(width*0.316)),9,29});
        label.Text(title);
        label.Foreground(ink);
        label.FontSize(bannerWidth>0 ? (bannerWidth<90 ? 13:16):width<124 ? 14:17);
        label.MaxLines(bannerWidth>0 ? 3:2);
        if (!bannerWidth) {
            label.TextAlignment(TextAlignment::Center);
            label.FontWeight({600});
        }
        label.TextWrapping(Microsoft::UI::Xaml::TextWrapping::Wrap);
        label.TextTrimming(TextTrimming::CharacterEllipsis);
        plate.Children().Append(label);
        if (!bannerWidth) return plate;
    }
    FontIcon symbol;
    symbol.Glyph(L"\uE8F1");
    symbol.FontSize(tile ? 19 : 21);
    symbol.Foreground(ink);
    symbol.Opacity(0.8);
    if (tile) {
        symbol.HorizontalAlignment(Microsoft::UI::Xaml::HorizontalAlignment::Right);
        symbol.VerticalAlignment(Microsoft::UI::Xaml::VerticalAlignment::Bottom);
        symbol.Margin({0,0,14,13});
    }
    plate.Children().Append(symbol);
    return plate;
}

Grid personPlate(std::string const& id,hstring const& name,bool clear) {
    Grid circle;
    uint32_t seed=2166136261u;
    for (unsigned char c:id) seed=(seed^c)*16777619u;
    circle.Background(desk::color(0x155C65));
    if (clear) {
        std::unique_ptr<AudImage,decltype(&aud_image_free)> raw(aud_glass_portrait(seed),aud_image_free);
        if (raw && aud_image_size(raw.get())==144*144*4) {
            Media::Imaging::WriteableBitmap bitmap(144,144);
            std::memcpy(bitmap.PixelBuffer().data(),aud_image_bytes(raw.get()),aud_image_size(raw.get()));
            bitmap.Invalidate();
            Media::ImageBrush fill;
            fill.ImageSource(bitmap);
            fill.Stretch(Media::Stretch::Fill);
            circle.Background(fill);
        }
    }
    std::wstring_view label{name};
    auto start=label.find_first_not_of(L" \t\r\n");
    if (start!=std::wstring_view::npos) {
        const bool pair=label[start]>=0xD800 && label[start]<=0xDBFF;
        TextBlock initial;
        initial.Text(hstring(label.substr(start,pair ? 2:1)));
        initial.FontSize(21);
        initial.FontWeight({600});
        initial.Foreground(desk::color(0xFFFFFF));
        initial.HorizontalAlignment(HorizontalAlignment::Center);
        initial.VerticalAlignment(VerticalAlignment::Center);
        initial.Margin({0,0,0,2});
        circle.Children().Append(initial);
    }
    return circle;
}
}

int MainWindow::selectedBook() {
    return grid_ ? BookGrid().SelectedIndex() : BookList().SelectedIndex();
}

void MainWindow::showBookplate() {
    if (!featured_) return;
    ContinuePlaceholder().Child(bookplate(featured_->id,winrt::to_hstring(featured_->title),true,ContinueCoverFrame().Width()));
    ContinuePlaceholder().Visibility(Visibility::Visible);
}

bool MainWindow::isCurrent(std::string const& id) const {
    return activePlayer() && !id.empty() && playing_.key.starts_with(id + "/");
}

void MainWindow::reflectFavorite(size_t index,bool animate) {
    if (index>=rows_.size() || index>=actions_.size()) return;
    auto& action=actions_[index];
    auto const& row=rows_[index];
    if (row.favorite<0 || !action.saveBook || !action.saveGlyph) return;
    const auto label=hstring(row.favorite ? L"取消收藏":L"加入收藏");
    if (action.saveMenu) action.saveMenu.Text(label);
    auto icon=action.saveGlyph;
    icon.UriSource(desk::symbol(row.favorite ? L"heart-fill":L"heart"));
    if (grid_ && !catalogContrast_) icon.Foreground(desk::color(row.favorite ? 0xFF91AA:0xFFFFFF));
    else icon.Foreground(row.favorite ? savedInk_:saveInk_);
    desk::label(action.saveBook,label+L" · "+winrt::to_hstring(row.title));
    Automation::AutomationProperties::SetItemStatus(action.saveBook,row.favorite ? L"已收藏":L"未收藏");
    if (!animate || !glassMoves()) return;
    // The artwork and hit area stay still. Only the glyph springs back.
    icon.CenterPoint({static_cast<float>(icon.Width()/2),static_cast<float>(icon.Height()/2),0});
    icon.ScaleTransition(nullptr);
    const float start=row.favorite ? 1.36f:0.68f;
    icon.Scale({start,start,1});
    Vector3Transition settle;
    settle.Duration(std::chrono::milliseconds(210));
    icon.ScaleTransition(settle);
    icon.Scale({1,1,1});
}

void MainWindow::revealPlay(size_t index) {
    if (index >= actions_.size() || index >= rows_.size()) return;
    auto const& view = actions_[index];
    auto const& row = rows_[index];
    const bool requested = view.hover || isCurrent(row.id) || selectedBook() == static_cast<int>(index);
    const bool show = row.quickPlay && requested;
    if (view.saveBook) {
        const bool showSave=!grid_ || requested || row.favorite==1;
        if (view.saveBook.Visibility()!=(showSave ? Visibility::Visible:Visibility::Collapsed))
            view.saveBook.Visibility(showSave ? Visibility::Visible:Visibility::Collapsed);
    }
    if (view.more) {
        const bool visible=view.hover || view.menuOpen || selectedBook()==static_cast<int>(index);
        view.more.Visibility(visible ? Visibility::Visible:Visibility::Collapsed);
    }
    if (view.badge) {
        const bool complete=row.completed && currentSection()==AUD_CATALOG && !isCurrent(row.id);
        const bool visible=complete || (requested && (!view.saveBook || style_.cover>=120) &&
            !view.time.Text().empty() && index<placeholders_.size() &&
            placeholders_[index].Visibility()==Visibility::Collapsed);
        if (glassMoves() && !view.badge.OpacityTransition()) {
            ScalarTransition fade;
            fade.Duration(std::chrono::milliseconds(155));
            view.badge.OpacityTransition(fade);
            Vector3Transition slide;
            slide.Duration(std::chrono::milliseconds(175));
            view.badge.TranslationTransition(slide);
        } else if (!glassMoves()) {
            view.badge.OpacityTransition(nullptr);
            view.badge.TranslationTransition(nullptr);
        }
        view.badge.Translation({0,visible ? 0.f:-3.f,0});
        view.badge.Opacity(visible ? 1.:0.);
    }
    if ((view.play.Visibility()==Visibility::Visible)==show) return;
    view.play.Visibility(show ? Visibility::Visible : Visibility::Collapsed);
    if (!show || !glassMoves() || !view.play.IsLoaded()) return;
    using namespace Microsoft::UI::Xaml::Media::Animation;
    // Leave the button at full hit size. Only its foreground expands.
    auto face=view.play.Content().as<Grid>();
    Microsoft::UI::Xaml::Media::CompositeTransform scale;
    face.RenderTransformOrigin({0.5,0.5});
    face.RenderTransform(scale);
    Storyboard intro;
    auto animate=[&](auto const& target, hstring const& property, double from, double to) {
        DoubleAnimation change;
        change.From(from);
        change.To(to);
        change.Duration(DurationHelper::FromTimeSpan(std::chrono::milliseconds(185)));
        change.FillBehavior(FillBehavior::Stop);
        CubicEase ease;
        ease.EasingMode(EasingMode::EaseOut);
        change.EasingFunction(ease);
        Storyboard::SetTarget(change,target);
        Storyboard::SetTargetProperty(change,property);
        intro.Children().Append(change);
    };
    animate(view.play,L"Opacity",0.46,1.);
    animate(scale,L"ScaleX",0.84,1.);
    animate(scale,L"ScaleY",0.77,1.);
    animate(scale,L"TranslateY",2.5,0.);
    intro.Begin();
}

// The active shelf row and the transport share a single animated bitmap.
// Inactive books need neither a timer nor a foreground raster.
void MainWindow::refreshShelfDisc() {
    const auto symbol=NowPlayMotion();
    const bool ready=glassLayout() && symbol.Visibility()==Visibility::Visible && symbol.Source();
    for (size_t i=0;i<actions_.size() && i<rows_.size();++i) {
        auto const& item=actions_[i];
        const bool live=ready && isCurrent(rows_[i].id);
        item.disc.Source(live ? symbol.Source():nullptr);
        item.disc.Visibility(live ? Visibility::Visible:Visibility::Collapsed);
        item.glyph.Visibility(live ? Visibility::Collapsed:Visibility::Visible);
    }
}

hstring MainWindow::localSummary(Row const& row) const {
    const auto fraction=std::clamp(row.progress,0,10000);
    const auto remaining=row.duration-(row.duration/10000)*fraction-(row.duration%10000)*fraction/10000;
    std::wstring value=fraction>0 ? L"已听 "+std::to_wstring(fraction/100)+L"%  ·  还剩 "+timestamp(remaining) :
        L"全长 "+timestamp(row.duration);
    value+=row.local.local_only ? L"  ·  进度仅存本机":L"  ·  已下载";
    return hstring(value);
}

void MainWindow::updateBookActions(bool force) {
    const bool pause = activePlayer() && audio_.state != 3;
    const bool changed=force || indicated_!=(activePlayer() ? playing_.key : "") || indicatedState_!=audio_.state;
    if (changed || (activePlayer() && !compact_ && BrowserView().Visibility()==Visibility::Visible))
        updateShelfPositions(changed);
    if (!changed) return;
    indicated_ = activePlayer() ? playing_.key : "";
    indicatedState_ = audio_.state;
    if (featured_) {
        const bool current = isCurrent(featured_->id);
        const bool running = current && pause;
        ContinuePlayLabel().Text(running ? L"暂停收听" : current || featured_->progress > 0 ? L"继续收听" : L"开始收听");
        ContinueGlyph().UriSource(desk::symbol(running ? L"pause-fill" : L"play-fill"));
        desk::label(ContinuePlay(), ContinuePlayLabel().Text() + L" · " + winrt::to_hstring(featured_->title));
    }
    for (size_t i = 0; i < actions_.size() && i < rows_.size(); ++i) {
        auto const& book = rows_[i];
        auto const& view = actions_[i];
        const bool current = isCurrent(book.id);
        const bool running = current && pause;
        const hstring text(running ? L"暂停收听" : current || book.progress > 0 ? L"继续收听" : L"立即播放");
        view.glyph.UriSource(desk::symbol(running ? L"pause-fill" : L"play-fill"));
        view.command.Text(text);
        view.command.Visibility(book.quickPlay ? Visibility::Visible : Visibility::Collapsed);
        const bool finished=book.completed && currentSection()==AUD_CATALOG && !current;
        if (view.badge) view.badge.Width(finished ? 52:76);
        if (!view.badge && book.local.state) {
            auto const& local=book.local;
            std::wstring label;
            switch (local.state) {
                case 1: label=L"排队中"; break;
                case 2: label=local.bytes_fraction<0 ? L"下载中":L"下载 "+std::to_wstring(local.bytes_fraction/100)+L"%"; break;
                case 3: label=L"已暂停"; break;
                case 4: label=local.due ? L"即将到期":book.progress==10000 ? L"已播完":L"可离线"; break;
                case 5: label=L"下载失败"; break;
                case 6: label=L"授权失效"; break;
                default: label=L"许可过期"; break;
            }
            view.time.Style(desk::style(local.state>=5 || local.due ? L"TransferWarning":L"TransferAccent"));
            view.time.Text(label);
        } else if (view.badge && finished) {
            view.time.Text(L"已听完");
        } else if (view.badge && current) {
            view.time.Text(audio_.state==3 ? L"已暂停":audio_.state==1 ? L"缓冲中":L"正在听");
        } else if (view.badge && book.duration>=3600000000LL) {
            view.time.Text(std::to_wstring(book.duration/3600000)+L" 小时");
        } else view.time.Text(hstring(book.duration > 0 ? timestamp(book.duration) : L""));
        if (view.signal) view.signal.Visibility(current ? Visibility::Visible:Visibility::Collapsed);
        desk::label(view.play, text + L" · " + winrt::to_hstring(book.title));
    }
    refreshShelfDisc();
    selectionChanged();
}

// These values are only for the active shelf cell. The next play command
// still resolves its position through the existing synchronization logic.
void MainWindow::updateShelfPositions(bool restore) {
    const auto duration=playing_.duration>0 ? playing_.duration:audio_.duration;
    const auto at=(std::max)(int64_t{0},audio_.position);
    const auto ratio=duration>0 ? std::min(1.,static_cast<double>(at)/duration):-1.;
    hstring line,summary;
    if (activePlayer()) {
        auto next=std::upper_bound(playing_.chapters.begin(),playing_.chapters.end(),at,
            [](int64_t t,Chapter const& chapter){return t<chapter.offset;});
        const auto state=audio_.state==3 ? L"已暂停":audio_.state==1 ? L"缓冲中":L"正在听";
        const hstring chapter=next==playing_.chapters.begin() || (next-1)->name.empty()
            ? hstring(state):winrt::to_hstring((next-1)->name);
        const auto percent=std::to_wstring(static_cast<int>(100*ratio))+L"%";
        const bool opening=ratio>=0 && ratio<0.01;
        line=hstring(opening ? L"刚开始":ratio>=0 ? percent:timestamp(at))+L" · "+chapter;
        const auto progress=opening ? std::wstring(L"刚开始  ·  "):ratio>=0 ? L"已听 "+percent+L"  ·  ":L"";
        summary=hstring(progress+timestamp(at))+L"  ·  "+chapter;
    }
    if (featured_) {
        const bool active=isCurrent(featured_->id);
        if (active || restore) {
            const auto text=active ? summary:featured_->local.state==4 ? localSummary(*featured_):winrt::to_hstring(featured_->subtitle);
            if (ContinueSubtitle().Text()!=text) {
                ContinueSubtitle().Text(text);
            }
            const double position=active && ratio>=0 ? 10000.*ratio:featured_->progress;
            ContinueProgress().Visibility(position>=0 ? Visibility::Visible:Visibility::Collapsed);
            ContinueProgress().Value((std::max)(0.,position));
        }
    }
    for (size_t i=0;i<actions_.size() && i<rows_.size();++i) {
        auto const& view=actions_[i];
        auto const& book=rows_[i];
        if (view.book!=book.id || !view.detail || !view.meter) continue;
        const bool active=isCurrent(book.id);
        if (!active && !restore) continue;
        const bool compactCredit=grid_ && !book.byline.empty();
        const auto text=active ? line:winrt::to_hstring(compactCredit ? book.byline:book.subtitle);
        if (view.detail.Text()!=text) {
            view.detail.TextHighlighters().Clear();
            view.detail.Text(text);
            if (!active) markMatch(view.detail,compactCredit ? book.bylineMatches:book.creditMatches);
        }
        if (restore) view.detail.FontWeight({static_cast<uint16_t>(active ? 600:400)});
        const double position=active && ratio>=0 ? 10000.*ratio:book.shelfFraction();
        const bool show=active ? position>=0:!book.completed && position>0 && position<10000;
        view.meter.Visibility(show ? Visibility::Visible:Visibility::Collapsed);
        if (show && view.meter.Value()!=position) view.meter.Value(position);
    }
}

void MainWindow::installActions(uint32_t i, Grid const& line, Grid const& art) {
    auto& view = actions_.emplace_back();
    auto const& book = rows_[i];
    auto button = view.play;
    button.Style(desk::style(L"CallToAction"));
    button.Width(grid_ ? 36 : 33);
    button.Height(grid_ ? 36 : 33);
    button.Padding({0,0,0,0});
    button.CornerRadius({19,19,19,19});
    button.HorizontalAlignment(grid_ ? HorizontalAlignment::Right : HorizontalAlignment::Center);
    button.VerticalAlignment(grid_ ? VerticalAlignment::Bottom : VerticalAlignment::Center);
    if (grid_) button.Margin({0,0,9,9});
    button.Visibility(Visibility::Collapsed);
    button.IsTabStop(false);
    view.glyph = desk::icon(L"play-fill", 16);
    Grid disc;
    disc.Width(button.Width());
    disc.Height(button.Height());
    view.disc.Stretch(Microsoft::UI::Xaml::Media::Stretch::Fill);
    view.disc.Visibility(Visibility::Collapsed);
    disc.Children().Append(view.glyph);
    disc.Children().Append(view.disc);
    button.Content(disc);
    art.Children().Append(button);
    if (grid_) {
        Border badge;
        badge.Width(rows_[i].completed && currentSection()==AUD_CATALOG ? 52:76);
        badge.Height(24);
        badge.Margin({8,8,0,0});
        badge.CornerRadius({12,12,12,12});
        badge.HorizontalAlignment(HorizontalAlignment::Left);
        badge.VerticalAlignment(VerticalAlignment::Top);
        badge.Background(desk::color(0x102E3B));
        badge.IsHitTestVisible(false);
        badge.Opacity(0);
        StackPanel content;
        content.Orientation(Orientation::Horizontal);
        content.HorizontalAlignment(HorizontalAlignment::Center);
        content.VerticalAlignment(VerticalAlignment::Center);
        content.Spacing(3);
        view.signal=desk::icon(L"audio-lines",13);
        view.signal.Foreground(desk::color(0x95E8D3));
        view.time.FontSize(11.5);
        view.time.FontWeight({600});
        view.time.Foreground(desk::color(0xFFFFFF));
        content.Children().Append(view.signal);
        content.Children().Append(view.time);
        badge.Child(content);
        art.Children().Append(badge);
        view.badge=badge;
    }
    auto hover = [weak=get_weak(),i,source=winrt::make_weak(button)](bool over) {
        if (auto self=weak.get(); self && i<self->actions_.size() && self->actions_[i].play==source.get()) {
            self->actions_[i].hover = over;
            self->revealPlay(i);
        }
    };
    line.Background(desk::color(0,0));
    line.PointerEntered([hover](auto&&, auto&&) { hover(true); });
    line.PointerExited([hover](auto&&, auto&&) { hover(false); });
    auto invoke = [weak=get_weak(),i,id=book.id,source=winrt::make_weak(button)](int action) {
        auto self = weak.get();
        if (!self || self->busy_ || self->demo_ || self->people_ || !self->ReloadButton().IsEnabled() ||
            self->BrowserView().Visibility()!=Visibility::Visible || self->LibraryOverlay().Visibility()==Visibility::Visible ||
            i >= self->rows_.size() || i >= self->actions_.size() || self->actions_[i].play != source.get() ||
            self->rows_[i].id != id) return;
        if (self->grid_) self->BookGrid().SelectedIndex(static_cast<int>(i));
        else self->BookList().SelectedIndex(static_cast<int>(i));
        if (action==3) self->requestPanel("transfers","title",self->rows_[i].title);
        else if (action == 2) self->favorite();
        else if (action == 1 || self->rows_[i].quickPlay) self->openBook(id, action == 0);
    };
    auto play = [invoke](auto&&, auto&&) { invoke(0); };
    auto consume = [](auto&&,auto&& args) { args.Handled(true); };
    button.DoubleTapped(consume);
    button.Click(play);
    MenuFlyout menu;
    view.command.Click(play);
    menu.Items().Append(view.command);
    MenuFlyoutItem detail;
    detail.Text(L"专辑详情");
    detail.Click([invoke](auto&&,auto&&) { invoke(1); });
    if (!book.local.state || book.local.resolved) menu.Items().Append(detail);
    if (book.local.state) {
        MenuFlyoutItem manage;
        manage.Text(L"管理这本书");
        manage.Click([invoke](auto&&,auto&&){ invoke(3); });
        menu.Items().Append(manage);
    }
    if (book.favorite >= 0) {
        MenuFlyoutItem favoriteItem;
        favoriteItem.Text(book.favorite ? L"取消收藏" : L"加入收藏");
        favoriteItem.Click([invoke](auto&&,auto&&) { invoke(2); });
        menu.Items().Append(favoriteItem);
        view.saveMenu=favoriteItem;
        if (currentSection()==AUD_CATALOG) {
            Button save;
            save.Style(desk::style(L"IconAction"));
            save.DoubleTapped(consume);
            save.Click([invoke](auto&&,auto&&) { invoke(2); });
            save.IsTabStop(false);
            view.saveGlyph=desk::icon(L"heart",grid_ ? 15:18);
            view.saveBook=save;
            if (grid_) {
                save.Width(28);
                save.Height(28);
                save.CornerRadius({14,14,14,14});
                save.Margin({0,7,7,0});
                save.HorizontalAlignment(HorizontalAlignment::Right);
                save.VerticalAlignment(VerticalAlignment::Top);
                Border glass;
                glass.Width(28);
                glass.Height(28);
                glass.CornerRadius({14,14,14,14});
                glass.Background(desk::color(0x102E3B,222));
                glass.Child(view.saveGlyph);
                save.Content(glass);
                view.saveLens=glass;
                art.Children().Append(save);
            } else {
                save.Content(view.saveGlyph);
                Grid::SetColumn(save,3);
                line.Children().Append(save);
            }
            reflectFavorite(i,false);
        }
    }
    line.ContextFlyout(menu);
    if (!grid_) {
        for (int k = 0; k < (view.saveBook ? 3:2); ++k) {
            ColumnDefinition trailing;
            trailing.Width({1,GridUnitType::Auto});
            line.ColumnDefinitions().Append(trailing);
        }
        view.time.Style(desk::style(L"Note"));
        Grid::SetColumn(view.time,2);
        line.Children().Append(view.time);
        Button more;
        more.Style(desk::style(L"IconAction"));
        more.Content(desk::icon(L"more-horizontal",18));
        more.Flyout(menu);
        more.DoubleTapped(consume);
        desk::label(more,L"更多操作 · " + winrt::to_hstring(book.title));
        Grid::SetColumn(more,view.saveBook ? 4:3);
        line.Children().Append(more);
    } else {
        const bool direct=book.favorite<0;
        Button more;
        more.Style(desk::style(L"IconAction"));
        more.Width(31);
        more.Height(31);
        more.Padding({0,0,0,0});
        more.CornerRadius({16,16,16,16});
        more.HorizontalAlignment(HorizontalAlignment::Left);
        more.VerticalAlignment(VerticalAlignment::Bottom);
        more.Margin({9,0,0,11});
        more.Visibility(Visibility::Collapsed);
        more.DoubleTapped(consume);
        Border lens;
        lens.Width(31);
        lens.Height(31);
        lens.CornerRadius({15.5,15.5,15.5,15.5});
        lens.Background(desk::color(0x102E3B));
        const auto icon=desk::icon(direct ? L"book-open":L"more-horizontal",16);
        icon.Foreground(desk::color(0xFFFFFF));
        lens.Child(icon);
        more.Content(lens);
        desk::label(more,hstring(direct ? L"专辑详情 · ":L"更多操作 · ")+winrt::to_hstring(book.title));
        if (direct) more.Click([invoke](auto&&,auto&&) { invoke(1); });
        else {
            more.Flyout(menu);
            auto keep=[weak=get_weak(),i,host=winrt::make_weak(more)](bool open) {
                if (auto self=weak.get();self && i<self->actions_.size() && self->actions_[i].more==host.get()) {
                    self->actions_[i].menuOpen=open;
                    self->revealPlay(i);
                }
            };
            menu.Opening([keep](auto&&,auto&&) {keep(true);});
            menu.Closed([keep](auto&&,auto&&) {keep(false);});
        }
        art.Children().Append(more);
        view.more=more;
        view.secondary=lens;
    }
}

// Keep the cover width chosen in Appearance. Distribute the leftover
// space between columns instead of leaving it all after the last book.
double MainWindow::coverCellWidth() {
    const double base=style_.cover+18.0;
    const auto available=BookGrid().ActualWidth()-12;
    const auto columns=(std::max)(1.0,std::floor(available/base));
    return (std::max)(base,std::floor(available/columns))-4;
}

void MainWindow::sizeCovers() {
    if (!grid_) return;
    const auto width=coverCellWidth();
    // An explicit ItemsWrapGrid.ItemWidth can outlive its data source and
    // clip larger artwork when the cover preference changes. Size each
    // native container instead and let the panel remeasure the first item.
    for (auto const& item : BookGrid().Items()) {
        auto cell=item.as<GridViewItem>();
        if (cell.Width()==width) break;
        cell.Width(width);
    }
}

void MainWindow::addRows(int selection) {
    auto items = winrt::single_threaded_observable_vector<Windows::Foundation::IInspectable>();
    const double cellWidth=grid_ ? coverCellWidth() : 0;
    const double coverWidth=static_cast<double>(style_.cover);
    const double coverHeight=std::round(coverWidth*152.0/124.0);
    auto old = std::move(covers_);
    auto prior = std::move(actions_);
    covers_.clear();
    actions_.clear();
    actions_.reserve(rows_.size());
    const bool local = !demo_ && currentSection() == AUD_DOWNLOADS;
    localRows_.clear();
    placeholders_.clear();
    BookList().ItemsSource(nullptr);
    BookGrid().ItemsSource(nullptr);
    BookGrid().Visibility(grid_ ? Visibility::Visible : Visibility::Collapsed);
    BookList().Visibility(grid_ ? Visibility::Collapsed : Visibility::Visible);
    LayoutButton().IsEnabled(!demo_ && !rows_.empty());
    showDensityChoices();
    LayoutGlyph().UriSource(desk::symbol(grid_ ? L"list" : L"grid"));
    ToolTipService::SetToolTip(LayoutButton(),box_value(hstring(grid_ ? L"切换到列表" : L"切换到封面网格")));
    for (uint32_t i = 0; i < rows_.size(); ++i) {
        auto const& row = rows_[i];
        auto name=winrt::to_hstring(row.title);
        auto info=winrt::to_hstring(row.subtitle);
        Grid line;
        line.Padding({7,8,7,8});
        if (grid_) {
            line.Width(coverWidth+14);
            line.Height(coverHeight+30+readingSize(40));
            RowDefinition artRow, textRow;
            artRow.Height({coverHeight,GridUnitType::Pixel});
            line.RowDefinitions().Append(artRow);
            line.RowDefinitions().Append(textRow);
            line.RowSpacing(7);
        } else if (!demo_) {
            ColumnDefinition artColumn, textColumn;
            artColumn.Width({54,GridUnitType::Pixel});
            line.ColumnDefinitions().Append(artColumn);
            line.ColumnDefinitions().Append(textColumn);
            line.ColumnSpacing(14);
        }
        if (!demo_) {
            Image cover;
            cover.Width(grid_ ? coverWidth : 54);
            cover.Height(grid_ ? coverHeight : people_ ? 54:64);
            cover.Loaded([weak = get_weak(), i](auto&& sender, auto&&) {
                if (auto window = weak.get(); window && i<window->covers_.size() && window->covers_[i]==sender)
                    window->loadCover(i, window->serial_);
            });
            Border frame;
            frame.CornerRadius({8,8,8,8});
            frame.Background(Microsoft::UI::Xaml::Media::SolidColorBrush(Windows::UI::Color{24,84,145,164}));
            Grid layers;
            auto blank = people_ ? personPlate(row.id,name,usesGlass()):bookplate(row.id,name,grid_,0,jacketPrint(row.id),coverWidth);
            if (people_) {
                frame.Width(54);
                frame.Height(54);
                frame.CornerRadius({27,27,27,27});
                frame.Background(nullptr);
            }
            // The image can still be decoding after its bytes arrive.
            // Retain the bookplate until WinUI can actually paint the cover.
            cover.ImageOpened([weak=get_weak(),i,placeholder=winrt::make_weak(blank)](auto&& sender,auto&&) {
                auto view=placeholder.get();
                if (view) view.Visibility(Visibility::Collapsed);
                if (auto self=weak.get(); self && i<self->covers_.size() && self->covers_[i]==sender) {
                    // Show the decoded image at full opacity on its first frame.
                    // No individual storyboard is needed for every tile.
                    self->paintSleeve(i);
                    self->revealPlay(i);
                    if (self->selectedBook()==static_cast<int>(i)) self->reflectSelection();
                }
            });
            covers_.push_back(cover);
            placeholders_.push_back(blank);
            layers.Children().Append(blank);
            cover.Stretch(Microsoft::UI::Xaml::Media::Stretch::UniformToFill);
            layers.Children().Append(cover);
            frame.Child(layers);
            if (people_) {
                line.Children().Append(frame);
                ColumnDefinition actionColumn;
                actionColumn.Width({1,GridUnitType::Auto});
                line.ColumnDefinitions().Append(actionColumn);
                Button open;
                open.Style(desk::style(usesGlass() ? L"GlassChoice":L"SoftAction"));
                StackPanel link;
                link.Orientation(Orientation::Horizontal);
                link.Spacing(5);
                TextBlock caption;
                caption.Text(L"查看作品");
                caption.FontSize(13);
                link.Children().Append(caption);
                link.Children().Append(desk::icon(L"chevron-right",13));
                open.Content(link);
                open.Margin({0,0,12,0});
                desk::label(open,L"查看作品 · "+name);
                open.Click([weak=get_weak(),i,serial=serial_,id=row.id](auto&&,auto&&) {
                    if (auto self=weak.get();self && self->serial_==serial && i<self->rows_.size() &&
                        self->rows_[i].id==id) self->openContributor(i);
                });
                Grid::SetColumn(open,2);
                line.Children().Append(open);
            } else {
                // One mount moves the shadow, bevel, artwork and controls
                // together. Only the inner frame clips to the jacket.
                Border mount,edge;
                Grid stack;
                mount.Width(cover.Width());
                mount.Height(cover.Height());
                edge.Margin({-7,-7,-7,-7});
                edge.IsHitTestVisible(false);
                frame.Tag(box_value(hstring(L"audnext.cover")));
                stack.Children().Append(frame);
                stack.Children().Append(edge);
                installActions(i,line,stack);
                auto& item=actions_.back();
                item.mount=mount;
                item.edge=edge;
                item.picture=frame;
                Canvas light;
                light.IsHitTestVisible(false);
                item.spot=Border();
                light.Children().Append(item.spot);
                layers.Children().Append(light);
                item.book=row.id;
                mount.Child(stack);
                cover.RegisterPropertyChangedCallback(UIElement::OpacityProperty(),
                    [weak=winrt::make_weak(edge)](auto const& obj,auto&&) {
                        if (auto target=weak.get()) target.Opacity(obj.template as<UIElement>().Opacity());
                    });
                edge.Unloaded([weak=get_weak(),i](auto const& sender,auto&&){
                    auto edge=sender.template as<Border>();
                    edge.Tag(nullptr);
                    edge.Background(nullptr);
                    if (auto self=weak.get(); self && i<self->actions_.size() && self->actions_[i].edge==edge)
                        self->actions_[i].artwork.reset();
                });
                if (i<old.size() && i<prior.size() && prior[i].book==row.id && old[i].Source() &&
                    (currentSection()==AUD_CATALOG || !grid_ || old[i].Width()>54)) {
                    item.largeCover=prior[i].largeCover;
                    item.png=std::move(prior[i].png);
                    cover.Source(old[i].Source());
                    blank.Visibility(Visibility::Collapsed);
                }
                if (grid_) {
                    positionCover(mount,false);
                    auto raise=[weak=get_weak(),border=winrt::make_weak(mount)](bool lifted) {
                        if (auto self=weak.get()) {
                            if (auto target=border.get()) self->positionCover(target,lifted);
                        }
                    };
                    line.PointerEntered([raise](auto&&,auto&&){ raise(true); });
                    line.PointerExited([raise](auto&&,auto&&){ raise(false); });
                }
                line.Children().Append(mount);
            }
        }
        StackPanel text;
        text.Spacing(grid_ ? 1 : 3);
        text.VerticalAlignment(grid_ ? Microsoft::UI::Xaml::VerticalAlignment::Top :
                                      Microsoft::UI::Xaml::VerticalAlignment::Center);
        TextBlock title, subtitle;
        title.Text(name);
        title.FontWeight({600});
        title.TextTrimming(TextTrimming::CharacterEllipsis);
        title.FontSize(readingSize(grid_ ? 15 : 16));
        const bool compactCredit=grid_ && !row.byline.empty();
        subtitle.Text(compactCredit ? winrt::to_hstring(row.byline):info);
        subtitle.TextTrimming(TextTrimming::CharacterEllipsis);
        subtitle.FontSize(readingSize(grid_ ? 12 : 13));
        subtitle.Style(desk::style(L"Note"));
        subtitle.Opacity(1);
        markMatch(title,row.titleMatches);
        if (!people_) markMatch(subtitle,compactCredit ? row.bylineMatches:row.creditMatches);
        text.Children().Append(title);
        text.Children().Append(subtitle);
        const bool showMeter = !row.completed && row.shelfFraction()>0 && row.shelfFraction()<10000;
        if (local || showMeter || i<actions_.size()) {
            ProgressBar progress;
            progress.Visibility(showMeter ? Visibility::Visible : Visibility::Collapsed);
            progress.Maximum(10000);
            progress.Value(showMeter ? row.shelfFraction() : 0);
            if (local) Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(progress,
                hstring(row.local.state<=3 ? L"下载进度 · ":L"收听进度 · ")+name);
            progress.Width(grid_ ? coverWidth-4 : 164);
            progress.HorizontalAlignment(Microsoft::UI::Xaml::HorizontalAlignment::Left);
            progress.Margin({0,3,0,0});
            text.Children().Append(progress);
            if (i<actions_.size()) {
                actions_[i].detail=subtitle;
                actions_[i].meter=progress;
            }
            if (local) localRows_.push_back({line,subtitle,progress});
        }
        if (grid_) Grid::SetRow(text,1);
        else if (!demo_) Grid::SetColumn(text,1);
        line.Children().Append(text);
        desk::label(line,name+L"\n"+info);
        if (grid_) {
            GridViewItem cell;
            cell.Margin({2,0,2,5});
            cell.Width(cellWidth);
            cell.HorizontalContentAlignment(Microsoft::UI::Xaml::HorizontalAlignment::Center);
            cell.Content(line);
            items.Append(cell);
        } else {
            ListViewItem cell;
            cell.HorizontalContentAlignment(Microsoft::UI::Xaml::HorizontalAlignment::Stretch);
            cell.Content(line);
            items.Append(cell);
        }
    }
    auto fill=[&](auto const& list) {
        list.ItemsSource(items);
        if (items.Size()) {
            if (selection>=0 && static_cast<uint32_t>(selection)<items.Size()) list.SelectedIndex(selection);
            list.ScrollIntoView(items.GetAt(list.SelectedIndex()<0 ? 0 : list.SelectedIndex()));
        }
    };
    if (grid_) fill(BookGrid());
    else fill(BookList());
    updateBookActions(true);
}

void MainWindow::copyAlbum(Result& result, AudReader* reader, AudAlbum* album) {
    result.album.title = aud_album_text(album, 0);
    result.album.credits = aud_album_text(album, 1);
    result.album.summary = aud_album_text(album, 2);
    result.album.restriction = aud_album_text(album, 3);
    result.album.duration = aud_album_duration(album);
    result.album.tint = aud_album_tint(album);
    result.album.key = aud_album_text(album, 4);
    result.album.target = aud_album_target(album);
    for (uint32_t i = 0; i < aud_album_count(album); ++i) {
        result.album.chapters.push_back({aud_album_chapter(album, i), aud_album_offset(album, i), aud_album_chapter_end(album,i)});
    }
    result.album.artwork = copyImage(aud_album_jacket(album));
    result.album.backdrop = copyImage(aud_album_backdrop(album));
    result.current = aud_reader_is_current(reader) != 0;
}

MainWindow::Result MainWindow::media(AudReader* reader, Request const& job) {
    Result result;
    auto fail = [&]() {
        result.error = aud_reader_error(reader);
        result.signedOut = !aud_reader_active(reader);
    };
    if (job.action == Action::Thumbnail) {
        int32_t pending{};
        if (job.operation=="identity") {
            if (auto name=aud_reader_poll_identity(reader,&pending)) {
                result.accountName=name;
                std::unique_ptr<AudImage, decltype(&aud_image_free)> photo{
                    aud_reader_account_picture(reader), aud_image_free};
                if (photo) result.png=copyImage(photo.get());
            } else if (pending) result.imagePending=true;
            else if (!aud_reader_active(reader)) result.signedOut=true;
            return result;
        }
        std::unique_ptr<AudImage, decltype(&aud_image_free)> image{
            job.proof ? aud_reader_poll_thumbnail(reader, job.proof, &pending) : nullptr, aud_image_free};
        if (image) result.png = copyImage(image.get());
        else if (pending) result.imagePending = true;
        else if (!aud_reader_active(reader)) fail();
        return result;
    }
    if (job.action == Action::Detail || job.action == Action::Reopen) {
        std::unique_ptr<AudAlbum, decltype(&aud_album_free)> a{
            job.action == Action::Reopen ? aud_reader_reopen(reader) :
            job.command == 2 ? aud_reader_play_shelf(reader, job.item.c_str(), job.probe) :
            aud_reader_album(reader, job.item.c_str()), aud_album_free};
        if (!a) { fail(); return result; }
        copyAlbum(result, reader, a.get());
        if (job.command == 1 || job.command == 2) {
            result.audio = aud_reader_status_levels(reader,&result.levels);
            if (result.audio.state < 0 || !aud_reader_active(reader)) fail();
        }
        return result;
    }
    if (job.action == Action::Chapter && !aud_reader_chapter(reader, job.at, job.probe)) {
        fail();
    } else if (job.action == Action::Play && !aud_reader_play(reader, job.at, job.probe)) {
        fail();
    } else if (job.action == Action::Control && !(job.operation=="playing.chapter"
                   ? aud_reader_seek_playing_chapter(reader,job.item.c_str(),job.index)
                   : aud_reader_control(reader,job.command,job.at))) {
        fail();
        if (!result.signedOut) result.audio = aud_reader_status_levels(reader,&result.levels);
    } else {
        result.audio = aud_reader_status_levels(reader,&result.levels);
        if (result.audio.state < 0 || !aud_reader_active(reader)) fail();
        else if (result.audio.state == 4 || job.action == Action::Control || job.action == Action::Poll) {
            int changed = aud_reader_advance(reader);
            const auto revision = aud_reader_jacket_revision(reader);
            if (changed < 0) fail();
            else if (changed > 0 || (job.action == Action::Poll && result.audio.state >= 1 &&
                     result.audio.state <= 3 && revision && revision != job.jacketRevision)) {
                std::unique_ptr<AudAlbum, decltype(&aud_album_free)> a{aud_reader_playing(reader), aud_album_free};
                if (!a) { fail(); return result; }
                copyAlbum(result, reader, a.get());
                result.advanced = changed > 0;
                if (!result.advanced) result.jacketRevision = revision;
                result.rule = aud_reader_skip(reader);
                result.audio = aud_reader_status_levels(reader,&result.levels);
            }
        }
    }
    return result;
}

void MainWindow::changeProgress(Action action, int32_t choice) {
    if (busy_ || demo_ || LoginView().Visibility() == Visibility::Visible) return;
    Request job;
    job.action = action;
    job.command = choice;
    job.proof = conflictToken_;
    if (action == Action::Progress) {
        if (AlbumView().Visibility() == Visibility::Visible) job.item = album_.key;
        if (BrowserView().Visibility() == Visibility::Visible &&
            currentSection() == AUD_DOWNLOADS && ReloadButton().IsEnabled() &&
            LibraryOverlay().Visibility() != Visibility::Visible &&
            (download_.pending > 0 || --localRefreshIn_ <= 0)) {
            job.section = AUD_DOWNLOADS;
            job.options = localFilter_;
            job.query = winrt::to_string(SearchBox().Text());
            job.index = index_;
        }
        std::lock_guard lock{mutex_};
        if (pending_ || !transportPending_.empty() || polling_) return;
        if (transferView_ && !transferMenuOpen_ && !prompting_ && --transferRefreshIn_<=0 && ::GetKeyState(VK_LBUTTON)>=0 && LibraryOverlay().Visibility()==Visibility::Visible) {
            job.operation="transfers.monitor";
            job.at=transferView_->value;
            job.query=transferView_->transfers->query;
            for (auto const& row:transferView_->rows)
                if (!row.cover.empty()) job.transferCovers.push_back(row.key);
            job.proof=transferGeneration_;
        } else if (!offline_ && job.section != AUD_DOWNLOADS && badgeDelay_-- <= 0) {
            job.operation = "badge.poll";
            job.at = InboxBadge().Tag() ? 1 : 0;
            badgeDelay_ = 0;
        }
        job.serial = serial_;
        pending_ = std::move(job);
        changed_.notify_one();
    } else {
        busy_ = true;
        PlaybackSpeed().IsEnabled(false);
        enqueue(std::move(job));
    }
}

void MainWindow::displayProgress(Result const& result) {
    auto info = result.progress;
    SyncPanel().Visibility(offline_ || info.state == 0 ? Visibility::Collapsed : Visibility::Visible);
    bool conflict = info.state == 3;
    conflictToken_ = info.token;
    UseLocal().Visibility(conflict ? Visibility::Visible : Visibility::Collapsed);
    UseRemote().Visibility(conflict ? Visibility::Visible : Visibility::Collapsed);
    RetryProgress().Visibility(conflict ? Visibility::Collapsed : Visibility::Visible);
    auto label = winrt::to_hstring(result.progressText);
    if (conflict) {
        std::wstring remote = info.remote_ms < 0 ? L"未开始" : timestamp(info.remote_ms);
        label = label + L"  本机 " + hstring(timestamp(info.local_ms)) + L"  站点 " + hstring(remote) +
                L"。保留站点位置后，本次只补充收听历史。";
    }
    if (SyncText().Text() != label) SyncText().Text(label);
}

bool MainWindow::playable() const {
    return download_.local ? download_.state == 4 : album_.restriction.empty();
}

void MainWindow::download(int32_t command) {
    if (busy_ || AlbumView().Visibility() != Visibility::Visible) return;
    if (command == 3 && follows_ && activePlayer()) return;
    Request job;
    job.action = Action::Download;
    job.command = command;
    busy_ = true;
    DownloadButton().IsEnabled(false);
    RemoveButton().IsEnabled(false);
    enqueue(std::move(job));
}

void MainWindow::displayDownload(Result const& result) {
    auto previous = download_;
    download_ = result.download;
    auto info = download_;
    if (previous.pending && !info.pending) localRefreshIn_ = 0;
    DownloadTab().Text(info.pending ? L"本机下载 (" + std::to_wstring(info.pending) + L")" : std::wstring(L"本机下载"));
    if (AlbumView().Visibility() != Visibility::Visible) {
        if (!demo_ && currentSection() == AUD_DOWNLOADS && !result.downloadText.empty() &&
            ReloadButton().IsEnabled()) {
            const bool pages=index_>0 || Next().IsEnabled();
            std::wstring prefix=pages ? L"第 " + std::to_wstring(index_+1) + L" 页  ·  " : std::wstring{};
            if (!SearchBox().Text().empty() || localFilter_)
                prefix+=std::wstring(pages?L"本页匹配 ":L"匹配 ")+std::to_wstring(rows_.size())+L" 本  ·  本机";
            auto text=hstring(prefix)+winrt::to_hstring(result.downloadText);
            if (Status().Text()!=text) Status().Text(text);
        }
        return;
    }
    bool transferring = info.state == 1 || info.state == 2;
    bool active = follows_ && activePlayer();
    if (result.downloadTitle.empty()) {
        // A batch may remove this local edition while its panel is open.
        // The resulting profile overview must never be shown as album data.
        if (previous.local && info.state>=0 && !busy_ && LibraryOverlay().Visibility()!=Visibility::Visible)
            leaveAlbum();
        else download_=previous;
        return;
    }
    RoomSource().Visibility(info.local && info.state==4 ? Visibility::Visible:Visibility::Collapsed);
    const auto title=winrt::to_hstring(result.downloadTitle);
    const auto caption=winrt::to_hstring(result.downloadCaption);
    const auto hint=winrt::to_hstring(result.downloadText.empty() ? result.downloadCaption:result.downloadText);
    if (title!=DownloadSource().Text() || caption!=DownloadInfo().Text() || previous.until!=info.until) {
        RoomSourceLabel().Text(offline_ ? L"离线收听":L"本机播放");
        desk::label(RoomSource(),hstring(L"下载管理 · ")+hint);
        DownloadSource().Text(title);
        DownloadInfo().Text(caption);
        const auto now=std::chrono::duration_cast<std::chrono::seconds>(std::chrono::system_clock::now().time_since_epoch()).count();
        const bool alert=info.state>4 || (info.state==4 && info.until<=now+3*86400);
        DownloadSource().Style(desk::style(alert ? L"TransferWarning":L"TransferAccent"));
    }
    const auto fraction=info.total>0 ? static_cast<int>(std::clamp(static_cast<double>(info.bytes)/info.total,0.,1.)*10000):-1;
    setSeal(albumSeal_,DownloadSeal(),std::clamp(info.state,0,7),fraction);
    TransferBar().Visibility((transferring || info.state == 3) && info.total > 0 ? Visibility::Visible : Visibility::Collapsed);
    TransferBar().Value(info.total > 0 ? static_cast<double>(info.bytes) / info.total : 0.0);
    DownloadButton().Visibility(info.allowed && (!info.local || info.state != 4 || result.canStream) ? Visibility::Visible : Visibility::Collapsed);
    DownloadButton().IsEnabled(info.state != 4 || !active);
    RemoveButton().Visibility(info.state > 0 && !transferring && !active ? Visibility::Visible : Visibility::Collapsed);
    RemoveButton().IsEnabled(!active);
    DownloadGlyph().Glyph(transferring ? L"\xE769" : info.state == 4 ? L"\xE768" : L"\xE896");
    DownloadLabel().Text(transferring ? L"暂停下载" : info.state == 3 ? L"继续下载" :
                         info.state == 4 ? (info.local ? L"在线播放" : L"本机播放") : info.state == 5 ? L"重试下载" :
                         info.state == 6 ? L"重新验证" : info.state == 7 ? L"更新许可" : L"下载专辑");
    if (previous.state != info.state || previous.local != info.local) renderStatus(follows_ ? audio_ : AudStatus{});
    if (downloadSmoke_ && !capturedTransfer_ && transferring && info.bytes > 0 && info.bytes < info.total) {
        capturedTransfer_ = true;
        snapshot(L"download");
    }
    if (downloadSmoke_ && info.state >= 3) {
        if (info.state != 4 || info.total == 0 || info.total != info.bytes ||
            DownloadButton().Visibility() != Visibility::Visible || DownloadLabel().Text() != L"本机播放") ExitProcess(61);
        quitApplication();
    }
}

void MainWindow::toggleAlbumAudio() {
    if (busy_ || !playable() || AlbumView().Visibility()!=Visibility::Visible) return;
    switch (follows_ ? audio_.state : 0) {
    case 1: case 2: audio(Action::Control, 1); break;
    case 3: audio(Action::Control, 2); break;
    case 4: audio(Action::Chapter, 0, 0); break;
    default: audio(Action::Play, 0, -1); break;
    }
}

void MainWindow::setupPlayback() {
    // A Canvas contributes no minimum size. Compute the crop from the
    // actual space after headers, licences, download progress and text scale.
    CoverSlot().SizeChanged([this](auto&&,auto&& args) {
        const double width=args.NewSize().Width,height=args.NewSize().Height;
        if (width<1 || height<1) return;
        const auto h=std::floor(std::min({height,width*1.09,366.}));
        const auto w=std::round(h*0.8);
        CoverFrame().Width(w);
        CoverFrame().Height(h);
        Canvas::SetLeft(CoverFrame(),std::round((width-w)/2));
        Canvas::SetTop(CoverFrame(),std::round((height-h)*0.48));
        const auto key=std::clamp(std::round(h*0.2),32.,48.);
        const auto inset=std::round(key*0.24);
        CoverKey().Width(key);
        CoverKey().Height(key);
        CoverKey().Margin(Thickness{0,0,inset,inset});
        queueGlass();
    });
    AlbumDirectory().SizeChanged([this](auto&&,auto&& args) {
        const auto width=args.NewSize().Width;
        ReadAlongTitle().Visibility(width<385 ? Visibility::Collapsed:Visibility::Visible);
        const double pad=width<440 ? 16.:24.;
        NotesScroll().Margin({pad,pad,pad,pad});
    });
    CoverTap().Tapped([this](auto&&,auto&&){ albumPage(!readingNotes_); });
    FullDescription().Click([this](auto&&,auto&&){ albumPage(!readingNotes_); });
    TimeMode().Click([this](auto&&,auto&&){ advanceClock(false); });
    SharedPoint().Click([this](auto&&,auto&&) { if (album_.target>=0) jump(album_.target); });
    ManageDownloads().Click([this](auto&&,auto&&) {
        if (!busy_ && AlbumView().Visibility()==Visibility::Visible) requestPanel("transfers");
    });
    DownloadButton().Click([this](auto&&, auto&&) {
        download(download_.state == 1 || download_.state == 2 ? 2 : download_.state == 4 ? (download_.local ? 5 : 4) : download_.state == 7 ? 6 : 1);
    });
    CancelRemove().Click([this](auto&&, auto&&) { RemoveFlyout().Hide(); });
    ConfirmRemove().Click([this](auto&&, auto&&) {
        RemoveFlyout().Hide();
        download(3);
    });
    progressTimer_ = BookList().DispatcherQueue().CreateTimer();
    progressTimer_.Interval(std::chrono::seconds(1));
    progressTimer_.Tick([weak = get_weak()](auto&&, auto&&) {
        if (auto self = weak.get()) {
            if (!self->offline_ && !self->demo_) {
                const bool visible = self->presenceVisible();
                std::lock_guard lock{self->mutex_};
                self->presencePending_ = visible;
                self->changed_.notify_one();
            }
            if (!self->backgroundHidden()) self->changeProgress(Action::Progress);
        }
    });
    RetryProgress().Click([this](auto&&, auto&&) { changeProgress(Action::Sync); });
    UseLocal().Click([this](auto&&, auto&&) { changeProgress(Action::Sync, 1); });
    UseRemote().Click([this](auto&&, auto&&) { changeProgress(Action::Sync, 2); });
    timer_ = BookList().DispatcherQueue().CreateTimer();
    timer_.Interval(std::chrono::milliseconds(200));
    timer_.Tick([weak = get_weak()](auto&&, auto&&) {
        if (auto self = weak.get(); self && !self->busy_ && !self->polling_ && !self->scrub_.IsRunning()) {
            self->audio(Action::Poll);
        }
    });
    scrub_ = BookList().DispatcherQueue().CreateTimer();
    scrub_.Interval(std::chrono::milliseconds(220));
    scrub_.IsRepeating(false);
    scrub_.Tick([weak = get_weak()](auto&&, auto&&) {
        if (auto self = weak.get()) {
            // A pause while dragging is not a seek. A queue change must
            // not apply a stale thumb position to the following episode.
            if (self->seekPressed_ || ::GetKeyState(VK_LBUTTON)<0) {
                self->scrub_.Interval(std::chrono::milliseconds(220));
                self->scrub_.Start();
                return;
            }
            self->seekPressed_ = false;
            self->clearPreview(true);
            const bool dock=self->scrubbingBar_;
            if (!self->scrubCurrent(dock) || self->scrubSpan_.end<=self->scrubSpan_.start) return;
            const auto slider=dock ? self->NowSeek():self->SeekBar();
            const auto target=std::clamp(static_cast<int64_t>(slider.Value()),
                                         self->scrubSpan_.start,self->scrubSpan_.end-1);
            if (dock) self->seekNow(target);
            else self->jump(target);
        }
    });
    BookList().DoubleTapped([this](auto&&, auto&&) { openAlbum(); });
    DetailButton().Click([this](auto&&, auto&&) { openAlbum(); });
    BackToShelf().Click([this](auto&&, auto&&) { leaveAlbum(); });
    auto toggle=[this](auto&&,auto&&) { toggleAlbumAudio(); };
    for (auto const& key:{ToggleAudio(),CoverKey(),RoomKey()}) key.Click(toggle);
    RoomTap().Tapped(toggle);
    ViewQueue().Click([this](auto&&, auto&&) { requestPanel("order.current"); });
    PreviousChapter().Click([this](auto&&, auto&&) { audio(Action::Control, 4); });
    NextChapter().Click([this](auto&&, auto&&) { audio(Action::Control, 5); });
    RewindAudio().Click([this](auto&&, auto&&) { skipSeconds(-1); });
    ForwardAudio().Click([this](auto&&, auto&&) { skipSeconds(1); });
    StopAudio().Click([this](auto&&, auto&&) { audio(Action::Control, 0); });
    setupChapters();
    setupRoom();
}

void MainWindow::openAlbum() {
    auto row = selectedBook();
    if (busy_ || demo_ || !ReloadButton().IsEnabled() || row < 0 || static_cast<size_t>(row) >= rows_.size()) return;
    if (people_) openContributor(static_cast<size_t>(row));
    else openBook(rows_[row].id,false);
}

void MainWindow::resetAlbum() {
    dismissSound();
    discardAlbumGlass();
    for (auto const& menu : {JumpOptions(),SkipOptions(),SleepOptions(),RemoveFlyout(),RemoveCaptionsFlyout()})
        if (menu.IsOpen()) menu.Hide();
    closeCaptions();
    scrub_.Stop();
    clearPreview();
    AlbumView().Visibility(Visibility::Collapsed);
    playbackIcon(false,-1);
    Artwork().Source(nullptr);
    EntryThumbnail().Source(nullptr);
    AlbumTitle().Text(L"");
    Credits().Text(L"");
    Summary().Text(L"");
    readingNotes_=false;
    for (auto const& field:{NotesTitle(),NotesCredits(),NotesDetails(),ChapterHeading()}) field.Text(L"");
    NotesBody().Blocks().Clear();
    arrangingChapters_=true;
    ChapterQuery().Text(L"");
    ChapterGroup().Items().Clear();
    Chapters().ItemsSource(nullptr);
    arrangingChapters_=false;
    locator_={};
    jumpChapter_=-1;
    JumpTarget().Text(L"");
    Elapsed().Text(L"");
    chapterLabels_.clear();
    chapterMatches_.clear();
    sounding_ = -1;
    PlayerStatus().Text(L"");
    DownloadInfo().Text(L"");
    DownloadSource().Text(L"");
    RoomSource().Visibility(Visibility::Collapsed);
    ToolTipService::SetToolTip(RoomSource(),nullptr);
    download_ = {};
    album_ = {};
    follows_ = false;
    highlighted_ = -1;
    polling_ = false;
    BrowserView().IsHitTestVisible(true);
}

void MainWindow::albumPage(bool notes,bool animate) {
    if (animate && (room_ || AlbumView().Visibility()!=Visibility::Visible ||
        AlbumDirectory().Visibility()!=Visibility::Visible)) return;
    const bool changed=notes!=readingNotes_;
    readingNotes_=notes;
    selectTab(3,notes ? 1:0,animate);
    ChapterSurface().Visibility(notes ? Visibility::Collapsed:Visibility::Visible);
    ChapterHeading().Visibility(notes ? Visibility::Collapsed:Visibility::Visible);
    AlbumNotes().Visibility(notes ? Visibility::Visible:Visibility::Collapsed);
    const auto tip=notes ? L"返回目录":L"查看完整书名、演职人员和简介";
    desk::label(FullDescription(),tip);
    SummaryIcon().UriSource(desk::symbol(notes ? L"playlist":L"book-open"));
    auto first=album_.summary.substr(0,album_.summary.find_first_of("\r\n"));
    Summary().Text(notes ? hstring(L"返回目录"):first.empty() ? hstring(L"专辑信息"):winrt::to_hstring(first));
    queueGlass();
    refreshGlassRows();
    if (!animate || !changed || !glassMoves()) return;
    using namespace Microsoft::UI::Xaml::Media::Animation;
    // Keep the segmented control in place. Neither the search field nor
    // the reader is rebuilt when the other surface comes forward.
    auto incoming=notes ? AlbumNotes():ChapterSurface();
    Media::TranslateTransform slide;
    incoming.RenderTransform(slide);
    Storyboard intro;
    auto reveal=[&](auto const& target,hstring const& name,double from,double to,int ms) {
        DoubleAnimation change;
        change.From(from);
        change.To(to);
        change.Duration(DurationHelper::FromTimeSpan(std::chrono::milliseconds(ms)));
        change.FillBehavior(FillBehavior::Stop);
        CubicEase ease;
        ease.EasingMode(EasingMode::EaseOut);
        change.EasingFunction(ease);
        Storyboard::SetTarget(change,target);
        Storyboard::SetTargetProperty(change,name);
        intro.Children().Append(change);
    };
    reveal(incoming,L"Opacity",0.34,1.,190);
    reveal(slide,L"X",notes ? 18.:-16.,0.,280);
    intro.Completed([weak=get_weak()](auto&&,auto&&){ if (auto self=weak.get()) self->queueGlass(); });
    intro.Begin();
}

void MainWindow::sizeAlbum(double width, double height) {
    if (height < 1 || width < 1) return;
    const bool tight = height < 600;
    const bool narrow = width < 905;
    const bool dense = height < 495;
    const double side=(std::clamp)(width*0.323,200.0,368.0);
    auto showLabels = narrow ? Visibility::Collapsed : Visibility::Visible;
    AlbumTools().Spacing(narrow ? 3 : 6);
    PlaybackButtons().Spacing(narrow ? 5 : 11);
    AlbumAux().Spacing(narrow ? 1 : 4);
    for (auto const& button : {StopAudio(),VolumeButton(),AddInstant(),RepeatButton(),MiniButton()})
        button.Width(narrow ? 32 : 35);
    for (auto const& label : {ReverseLabel(), LocateLabel(), JumpLabel(), ChapterActionsLabel()})
        label.Visibility(showLabels);
    SkipLabel().MaxWidth(narrow ? 87 : 184);
    renderSkipLabel();
    SkipLabel().Visibility(width<670 ? Visibility::Collapsed : Visibility::Visible);
    SleepLabel().Visibility(width < 760 ? Visibility::Collapsed : Visibility::Visible);
    AlbumBody().ColumnSpacing(narrow ? 18 : 26);
    AlbumHeader().Width(side);
    AlbumHeader().Padding(tight ? Thickness{12,14,12,9} : Thickness{18,22,18,14});
    AlbumHeader().RowSpacing(tight ? 4 : 8);
    FullDescription().Visibility(dense ? Visibility::Collapsed : Visibility::Visible);
    Credits().Visibility(dense || album_.credits.empty() ? Visibility::Collapsed : Visibility::Visible);
    NotesTitle().FontSize(std::min(30.,readingSize(24)));
    NotesBody().FontSize(readingSize(16));
    NotesBody().LineHeight(readingSize(27));
    NotesCredits().FontSize(readingSize(14));
    NotesDetails().FontSize(readingSize(13));
    DownloadInfo().MaxLines(1);
    const auto available=side-(tight ? 24:36);
    DownloadSeal().Visibility(available<217 || dense ? Visibility::Collapsed:Visibility::Visible);
    ManageLabel().Visibility(available<221 ? Visibility::Collapsed:Visibility::Visible);
    ManageLabel().Text(available<255 ? L"管理":L"下载管理");
    DownloadSource().FontSize(available<260 ? 12:13);
    AlbumView().RowSpacing(tight ? 7 : 13);
    const double pad=narrow ? 18 : 27;
    AlbumView().Padding(Thickness{pad,tight ? 8.0 : 14.0,pad,tight ? 9.0 : 16.0});
    RoomField().Margin(Thickness{-pad,tight ? -8.0 : -14.0,-pad,tight ? -9.0 : -16.0});
    AlbumColour().Margin(RoomField().Margin());
    sizeRoom();
    AlbumTitle().FontSize((std::min)(readingSize(tight ? 20 : 23), 26.0));
    Summary().FontSize((std::min)(readingSize(13),16.0));
    Credits().FontSize((std::min)(readingSize(13),17.0));
}

void MainWindow::displayAlbumArtwork() {
    auto tint=album_.tint;
    auto stop=[tint](double offset,uint8_t alpha){
        Microsoft::UI::Xaml::Media::GradientStop point;
        point.Offset(offset);
        point.Color(Windows::UI::Color{alpha,static_cast<uint8_t>(tint>>16),
            static_cast<uint8_t>(tint>>8),static_cast<uint8_t>(tint)});
        return point;
    };
    Microsoft::UI::Xaml::Media::LinearGradientBrush shade;
    shade.StartPoint({0,0});
    shade.EndPoint({1,0.7f});
    shade.GradientStops().Append(stop(0,53));
    shade.GradientStops().Append(stop(1,10));
    AlbumHeader().Background(shade);
    CoverPlaceholder().Visibility(album_.artwork.empty() ? Visibility::Visible : Visibility::Collapsed);
    Artwork().Source(nullptr);
    if (!album_.artwork.empty()) showImage(Artwork(), album_.artwork);
    if (room_) {
        RoomCover().Source(Artwork().Source());
        RoomFallback().Visibility(CoverPlaceholder().Visibility());
        RoomImage().Source(nullptr);
        if (!album_.backdrop.empty()) showImage(RoomImage(), album_.backdrop);
    }
}

void MainWindow::displayAlbum(Result const& result, Request const* opening) {
    closeCaptions();
    discardAlbumGlass();
    album_ = result.album;
    EntryThumbnail().Source(nullptr);
    linkShelfCover(opening);
    showRule(result.rule);
    Bookmarks().Visibility(!album_.key.empty() ? Visibility::Visible : Visibility::Collapsed);
    follows_ = result.current && activePlayer();
    updateHeart();
    BrowserView().Visibility(Visibility::Collapsed);
    AlbumView().Visibility(Visibility::Visible);
    prepareAlbumGlass();
    AlbumTitle().Text(winrt::to_hstring(album_.title));
    clearPreview();
    SharedPoint().Visibility(album_.target == -1 ? Visibility::Collapsed : Visibility::Visible);
    SharedPoint().Content(winrt::box_value(album_.target < 0 ? hstring(L"分享位置已失效") :
        hstring(L"分享位置  ·  " + timestamp(album_.target))));
    std::string credits=album_.credits;
    for (auto at = credits.find('\n'); at != std::string::npos; at = credits.find('\n',at+1))
        credits.replace(at,1,"  ·  ");
    Credits().Text(winrt::to_hstring(credits));
    Credits().Visibility(credits.empty() || (AlbumView().ActualHeight()>0 && AlbumView().ActualHeight()<495) ?
        Visibility::Collapsed:Visibility::Visible);
    NotesTitle().Text(AlbumTitle().Text());
    NotesCredits().Text(winrt::to_hstring(album_.credits));
    NotesCredits().Visibility(album_.credits.empty() ? Visibility::Collapsed:Visibility::Visible);
    std::wstring details;
    if (!album_.chapters.empty()) details=L"共 "+std::to_wstring(album_.chapters.size())+L" 章";
    if (album_.duration>0) {
        if (!details.empty()) details+=L"  ·  ";
        details+=L"全长 "+timestamp(album_.duration);
    }
    NotesDetails().Text(details);
    NotesDetails().Visibility(details.empty() ? Visibility::Collapsed:Visibility::Visible);
    renderNotes(NotesBody(),album_.summary);
    NotesScroll().ChangeView(nullptr,box_value(0.).as<Windows::Foundation::IReference<double>>(),nullptr,true);
    albumPage(false,false);
    displayAlbumArtwork();
    highlighted_ = sounding_ = -1;
    findChapters(true);
    displayDownload(result);
    renderStatus(follows_ ? audio_ : AudStatus{});
    renderTransport();
    queueGlass();
    if (opening && opening->operation.starts_with("cover.")) {
        showCoverMove();
        if (offlineSmoke_ && opening->action==Action::Detail) snapshot(L"arrival");
    }
    if ((siteSmoke_ || offlineSmoke_) && playerStep_ == 9) {
        if (!follows_ || compact_ || audio_.state != 2) ExitProcess(74);
        if (siteSmoke_) logout();
        else quitApplication();
        return;
    }
    if (downloadSmoke_) {
        if (!download_.allowed || download_.state != 0 || DownloadButton().Visibility() != Visibility::Visible) ExitProcess(62);
        // The loopback album has only two tracks. Exercise a long native
        // directory without changing the reader's edition or playing it.
        fixtureChapters_=std::move(album_.chapters);
        fixtureDuration_=album_.duration;
        for (int64_t i=0;i<1316;++i)
            album_.chapters.push_back({"森林来信 · 第 "+std::to_string(i+1)+" 集",i*240000,(i+1)*240000});
        album_.duration=album_.chapters.back().end;
        findChapters(true);
        if (ChapterGroup().Items().Size()!=14 || Chapters().Items().Size()!=100) ExitProcess(244);
        ChapterGroup().SelectedIndex(12);
        renderStatus({});
        snapshot(L"chaptergroups");
    } else if (siteSmoke_ || offlineSmoke_) {
        if (chapterMatches_.size() != 2 || album_.artwork.empty() || !album_.summary.starts_with("森林 & 海岸\n") ||
            !album_.summary.ends_with("朝灯塔走去。") || !ToggleAudio().IsEnabled()) ExitProcess(51);
        applyRate(selectionRate_,false,150,0);
    }
}

void MainWindow::jump(int64_t position) {
    if (busy_ || !playable() || album_.duration <= 0) return;
    if (position < 0) position = 0;
    if (position >= album_.duration) position = album_.duration - 1;
    if (follows_ && activePlayer()) audio(Action::Control, 3, position);
    else audio(Action::Play, 0, position);
}

void MainWindow::audio(Action action, int32_t command, int64_t at, int skipDirection) {
    if (busy_) return;
    Request job;
    job.action = action;
    job.command = command;
    job.at = at;
    if (skipDirection) {
        job.item=playing_.key;
        job.skipDirection=skipDirection;
        job.skipFrom=audio_.position;
    }
    job.probe = siteSmoke_ || offlineSmoke_;
    if (action == Action::Poll) {
        job.backgroundPoll = backgroundHidden();
        job.jacketRevision = jacketRevision_;
        // Monitoring must never supersede navigation, search or artwork.
        std::lock_guard lock{mutex_};
        if (pending_ || !transportPending_.empty() || polling_) return;
        polling_ = true;
        job.serial = serial_;
        pending_ = std::move(job);
        changed_.notify_one();
        return;
    }
    scrub_.Stop();
    clearPreview(command==3 && !skipDirection);
    busy_ = true;
    enqueue(std::move(job));
}

void MainWindow::renderStatus(AudStatus status) {
    showLevels(false,status.state);
    bool active = status.state >= 1 && status.state <= 3;
    bool allowed = playable();
    if (download_.state == 4) DownloadButton().IsEnabled(!active);
    RemoveButton().Visibility(!active && download_.state>=3 ? Visibility::Visible:Visibility::Collapsed);
    RemoveButton().IsEnabled(!active);
    RewindAudio().IsEnabled(active);
    ForwardAudio().IsEnabled(active);
    StopAudio().IsEnabled(active);
    AddInstant().IsEnabled(active);
    updateBookmarkButton(false,active);
    ToggleAudio().IsEnabled(allowed);
    for (auto const& key:{CoverKey(),RoomKey()}) {
        key.Visibility(allowed ? Visibility::Visible:Visibility::Collapsed);
        key.IsEnabled(allowed);
    }
    const bool hasProgress=allowed && (active || status.state==4) && album_.duration>0;
    const auto done=hasProgress ? std::clamp(static_cast<double>(status.position)/album_.duration,0.,1.):0.;
    for (auto const& track:{CoverKeyTrack(),RoomKeyTrack()})
        track.Visibility(hasProgress ? Visibility::Visible:Visibility::Collapsed);
    // Lengths are measured in stroke widths. The centreline is 39 points
    // in diameter in the view box, independent of the output DPI.
    for (auto const& arc:{CoverKeyArc(),RoomKeyArc()}) {
        arc.StrokeDashOffset((1.-done)*61.26);
        arc.Visibility(done>0 ? Visibility::Visible:Visibility::Collapsed);
    }
    playbackIcon(false,allowed ? status.state:-1);
    refreshChapterAction();
    SharedPoint().IsEnabled(allowed && album_.target>=0);
    JumpTime().IsEnabled(allowed && album_.duration > 0);
    RoomJump().IsEnabled(JumpTime().IsEnabled());
    if (!allowed && JumpOptions().IsOpen()) JumpOptions().Hide();
    LocateChapter().IsEnabled(active);
    ReadAlong().IsEnabled(active);
    FocusButton().IsEnabled(allowed || room_);
    if (!active && (room_ || CaptionPanel().Visibility()==Visibility::Visible)) {
        if (room_) {
            // Keep the room open at the end of a book; invalidate the
            // active track's subtitle view until the next play.
            roomRequested_=roomEditor_=false;
            captions_.reset();
        } else closeCaptions();
    }
    SeekBar().IsEnabled(allowed);
    auto start = download_.local ? L"本机播放" : download_.state == 4 ? L"在线播放" : L"播放";
    const bool paused = !active || status.state == 3;
    const hstring playAction(status.state == 3 ? L"继续" :
        (active ? L"暂停" : status.state == 4 ? L"重新播放" : start));
    if (ToggleAudio().Tag() == nullptr || winrt::unbox_value<hstring>(ToggleAudio().Tag()) != playAction) {
        ToggleAudio().Tag(box_value(playAction));
        for (auto const& glyph:{AlbumPlayGlyph(),CoverKeyGlyph(),RoomKeyGlyph()})
            glyph.UriSource(desk::symbol(paused ? L"play-fill" : L"pause-fill"));
        for (auto const& key:{CoverKey(),RoomKey()}) desk::tip(key,playAction+L"当前专辑");
        desk::tip(ToggleAudio(),playAction + L" (空格)");
    }
    MiniButton().Visibility(active ? Visibility::Visible : Visibility::Collapsed);
    SleepButton().IsEnabled(active);
    RepeatButton().IsEnabled(active);
    updateTimeline(false,status.position);
    std::wstring label;
    switch (status.state) {
    case 1: label = L"正在缓冲…"; break;
    case 2: label = L"正在播放"; break;
    case 3: label = L"已暂停"; break;
    case 4: label = L"播放结束"; break;
    default: label = L"双击章节可从指定位置播放"; break;
    }
    if (!allowed) label = download_.local ? L"请在下载完成且许可有效时播放" : winrt::to_hstring(album_.restriction).c_str();
    auto at = active && queue_.track && repeat_.upper>0 ?
        (std::min)(status.position,repeat_.upper-1) : status.position;
    if (active) highlightCue(at);
    if (room_) renderRoom();
    auto found = std::upper_bound(album_.chapters.begin(), album_.chapters.end(), at,
        [](int64_t pos, Chapter const& chapter) { return pos < chapter.offset; });
    int32_t row = static_cast<int32_t>(found - album_.chapters.begin()) - 1;
    auto chapter = row>=0 ? album_.chapters[row].offset : 0;
    auto end = row>=0 ? album_.chapters[row].end : album_.duration;
    const auto span=seekSpan(false);
    const bool local=span.scope!=SeekScope::Book;
    const auto length=std::max(int64_t{0},span.end-span.start);
    const auto elapsed=std::clamp(status.position-span.start,int64_t{0},length);
    auto percent=length>0 ? 100.0*elapsed/length : 0.0;
    wchar_t ratio[24]{};
    swprintf_s(ratio,L"%.2f%%",percent);
    if (previewAlbum_ || (!scrubbingBar_ && scrub_.IsRunning())) {
        // Keep the pointer preview visible while the sound continues.
    } else if (timeMode_ == 2) {
        auto rate=selectionRate_.percent ? selectionRate_.percent : 100u;
        auto remaining=[&](int64_t limit){
            return timestamp(((std::max)(int64_t{0},limit-status.position)*100+rate-1)/rate);
        };
        if (span.scope==SeekScope::Episode) Elapsed().Text(L"本集预计剩余 "+remaining(span.end));
        else Elapsed().Text(L"预计剩余  ·  本章 "+remaining(end)+L"  /  全书 "+remaining(album_.duration));
    } else {
        Elapsed().Text((local ? std::wstring(span.label())+L"  ":L"") + timestamp(elapsed) + L" / " + timestamp(length) + L"  ·  " +
            (percent > 0 && percent < 0.01 ? L"<0.01%" : ratio));
    }
    PreviousChapter().IsEnabled(active);
    NextChapter().IsEnabled(active && (queue_.track ? (queueHasMore_ || queue_.number < queue_.total) :
                                        static_cast<size_t>(row+1)<album_.chapters.size()));
    ViewQueue().Visibility(active && queue_.total ? Visibility::Visible : Visibility::Collapsed);
    if (active && queue_.total)
        ViewQueue().Content(winrt::box_value(hstring(L"队列 " + std::to_wstring(queue_.number) + L"/" + std::to_wstring(queue_.total) + (queueHasMore_ ? L"+" : L""))));
    auto sound = active ? row : -1;
    if (sound != sounding_) {
        markChapter(sounding_,false);
        markChapter(sound,true);
        sounding_ = sound;
    }
    if (sound >= 0) {
        for (auto const& part : chapterLabels_) {
            if (part.index == sound) {
                part.progress.Value(static_cast<double>((std::max)(int64_t{0},status.position-chapter)));
                break;
            }
        }
    }
    if (!active) {
        highlighted_=-1;
        if (status.state == 4) Chapters().SelectedIndex(-1);
    }
    if (active && row >= 0) {
        if (active) {
            label += L"  ·  ";
            label += winrt::to_hstring(album_.chapters[row].name).c_str();
        }
        if (highlighted_ != row) {
            highlighted_ = row;
            if (followChapter_) showChapter(row,false);
        }
    }
    if (active && sleep_.mode == 3) label = L"定时结束，已暂停";
    if (active && repeat_.current) label = std::wstring(repeatLabel().c_str()) + L"  ·  " + label;
    if (active && !substituted_) {
        switch (delivery_.route) {
        case 1: label = L"原音直放  ·  " + label; break;
        case 2: label = L"重封装  ·  " + label; break;
        case 3: label = L"HLS 转码  ·  " + label; break;
        case 4: label = L"本机下载  ·  " + label; break;
        case 5: label = L"已转 HLS  ·  " + label; break;
        }
    }
    if (active && substituted_) label = L"网络中断，已转本机  ·  " + label;
    if (active && GetTickCount64()<markUntil_) label=markResult_.c_str();
    if (active && volume_.disconnected) label = L"音频设备已断开，已暂停。点音量按钮选择输出设备。";
    PlayerStatus().Text(label);
}

void MainWindow::checkPlayer(AudStatus value) {
    if (offlineSmoke_ && inlineProbe_!=InlineProbe::Done) {
        if (inlineProbe_==InlineProbe::Playing && value.state==2 && value.audible>0) {
            if (rows_.empty() || !isCurrent(rows_.front().id) || selectedBook()!=0 || SearchBox().Text()!=L"森林" ||
                BrowserView().Visibility()!=Visibility::Visible || TransportBar().Visibility()!=Visibility::Visible) ExitProcess(117);
            inlineProbe_=InlineProbe::Snapshot;
            const auto point=AppWindow().Position();
            const auto bounds=AppWindow().Size();
            normalBounds_={point.X,point.Y,bounds.Width,bounds.Height};
            const auto scale=Root().XamlRoot().RasterizationScale();
            AppWindow().Resize({static_cast<int32_t>(784*scale),static_cast<int32_t>(585*scale)});
            snapshot(L"quick");
        } else if (inlineProbe_==InlineProbe::Pausing && value.state==3) {
            inlineProbe_=InlineProbe::Snapshot;
            openDirectory();
            snapshot(L"directory");
        }
        return;
    }
    if (playerStep_ == 0 && value.state == 2 && value.audible > 0) {
        ++playerStep_;
        schedule(1, 1);
    } else if (playerStep_ == 1 && value.state == 3) {
        if (sleep_.mode != 3) ExitProcess(79);
        if (!SleepButton().IsEnabled() || SkipButton().Visibility() != Visibility::Visible) ExitProcess(80);
        playerStep_ = -1;
        frames_ = value.audible;
        if (!shortcut(Windows::System::VirtualKey::S)) ExitProcess(126);
        IntroSeconds().Value(180);
        if (samplePosition_<0 || std::wstring_view(SkipGuide().Text()).find(L"完整播放")==std::wstring_view::npos) ExitProcess(126);
        IntroSeconds().Value(1);
        OutroSeconds().Value(1);
        snapshot(L"skip");
    } else if (playerStep_==-3 && value.state==3 && value.position==12000) {
        if (value.audible!=frames_) ExitProcess(128);
        playerStep_=-1;
        MenuFlyout nearby;
        bookmarkMenu(nearby);
        if (bookmarkTimes_.size()!=3 || bookmarkTimes_.back()!=13600 || nearby.Items().Size()!=5) ExitProcess(136);
        timeMode_=1;
        renderStatus(value);
        if (SeekBar().Minimum()!=8000 || SeekBar().Maximum()!=16000 || SeekBar().Value()!=12000 ||
            !toolIndicators_.intro || !toolIndicators_.outro) ExitProcess(135);
        previewAlbum_=true;
        scrubPreview(false,8500);
        snapshot(L"chapter");
    } else if (playerStep_==-7 && value.state==3 && value.position==12054) {
        if (value.audible!=frames_) ExitProcess(135);
        timeMode_=0;
        renderStatus(value);
        playerStep_=-4;
        skipSeconds(-1);
    } else if (playerStep_==-4 && value.state==3 && value.position==0) {
        if (value.audible!=frames_ || !showingSkip_) ExitProcess(129);
        playerStep_=-1;
        reflectAt(RewindAudio(),{11,6},false,false);
        snapshot(L"rewind");
    } else if (playerStep_ == 2 && value.state == 3 && value.position >= 8000) {
        if (value.position != 9000 || value.audible != frames_) ExitProcess(84);
        ++playerStep_;
        audio(Action::Control, 2);
    } else if (playerStep_ == 3 && value.state == 2 && value.position >= 9000 && value.audible > frames_) {
        if (!Artwork().Source()) ExitProcess(52);
        ++playerStep_;
        frames_ = value.audible;
        if (offlineSmoke_) snapshot(L"player");
        else leaveAlbum();
    } else if (playerStep_ == 5 && value.state == 2 && value.audible > frames_) {
        playerStep_=-8;
        frames_=value.audible;
        previewBackground(true);
    } else if (playerStep_ == -8 && value.state == 2 && value.audible > frames_) {
        playerStep_=6;
        previewBackground(false);
        snapshot(L"background");
    } else if (playerStep_ == 6 && value.state == 3 && (!offlineSmoke_ || backgroundQuery_)) {
        ++playerStep_;
        setCompact(true);
        if (!compact_ || !AppWindow().Presenter().as<Microsoft::UI::Windowing::OverlappedPresenter>().IsAlwaysOnTop()) ExitProcess(72);
        seekNow(3200);
    } else if (playerStep_ == 7 && value.state == 3 && value.position == 3200) {
        ++playerStep_;
        previewBackground(true);
        previewBackground(false);
        if (!compact_) ExitProcess(243);
        frames_ = value.audible;
        remote(Windows::Media::SystemMediaTransportControlsButton::Play);
    } else if (playerStep_ == 8 && value.state == 2 && value.audible > frames_) {
        if (sleep_.mode != 1 || sleep_.seconds < 1740) ExitProcess(85);
        ++playerStep_;
        snapshot(L"mini");
    }
}
}
