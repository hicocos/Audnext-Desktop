#include "pch.h"
#include "MainWindow.xaml.h"

namespace winrt::Audnext::implementation {
using Microsoft::UI::Xaml::Visibility;

void MainWindow::setupShelf() {
    BrowserView().SizeChanged([this](auto&&,auto&& args) {
        auto size=args.NewSize();
        if (size.Width < 1 || size.Height < 1) return;
        const bool narrow=size.Width<880;
        Sidebar().Width(narrow ? 162 : 190);
        ShelfContent().Padding(narrow ? Microsoft::UI::Xaml::Thickness{14,12,14,12} :
                                     Microsoft::UI::Xaml::Thickness{24,20,24,16});
        ShelfContent().RowSpacing(size.Height < 540 ? 8 : 14);
        ContinueCoverFrame().Width(size.Height < 540 ? 63 : 83);
        ContinueCoverFrame().Height(size.Height < 540 ? 75 : 102);
    });
    LayoutButton().Click([this](auto&&,auto&&) {
        if (!demo_ && !busy_ && ReloadButton().IsEnabled())
            requestPanel("layout",grid_ ? "0" : "1",{},currentSection());
    });
    BookGrid().DoubleTapped([this](auto&&,auto&&){openAlbum();});
    BookGrid().SelectionChanged([this](auto&&,auto&&){if (grid_) selectionChanged();});
    auto enter = [this](auto&&,auto&& args) {
        if (args.Key()==Windows::System::VirtualKey::Enter && selectedBook()>=0) {
            args.Handled(true);
            openAlbum();
        }
    };
    BookGrid().KeyDown(enter);
    BookList().KeyDown(enter);
    ScopeButton().Click([this](auto&&,auto&&){requestPanel("library");});
    ListShortcut().Click([this](auto&&,auto&&){requestPanel("lists");});
    AudioFavorites().Click([this](auto&&,auto&&){requestPanel("tracks");});
    ContinuePlay().Click([this](auto&&,auto&&){if(featured_)openBook(featured_->id,true);});
    ContinueDetail().Click([this](auto&&,auto&&){if(featured_)openBook(featured_->id,false);});
    CatalogFilters().Opening([this](auto&&,auto&&) {
        FilterProgress().SelectedIndex(static_cast<int>(filters_&3));
        FilterOrder().Items().Clear();
        sortOptions_.clear();
        int selected=0;
        auto add=[&](uint32_t code, hstring const& title){
            if ((filters_ & 20)==code) selected=static_cast<int>(sortOptions_.size());
            sortOptions_.push_back(code);
            FilterOrder().Items().Append(box_value(title));
        };
        if (!SearchBox().Text().empty()) add(0,L"相关度优先");
        add(4,L"书名排序");
        if (recentSort_) add(16,L"最近入库");
        SortNote().Text(recentSort_ ? L"最近入库按书目首次入库时间从新到旧排列。" : L"输入关键词后可按相关度排序。");
        FilterOrder().SelectedIndex(selected);
    });
    auto apply=[this](uint32_t options) {
        if (busy_) return;
        CatalogFilters().Hide();
        filters_ = options;
        switching_ = true;
        if (currentSection()==AUD_DOWNLOADS) SearchBox().Text(L"");
        selectSection(AUD_CATALOG);
        switching_ = false;
        request(0,false,true);
    };
    ApplyFilter().Click([this,apply](auto&&,auto&&) {
        auto i=FilterOrder().SelectedIndex();
        if (i>=0 && static_cast<size_t>(i)<sortOptions_.size() && FilterProgress().SelectedIndex()>=0)
            apply(sortOptions_[i] | static_cast<uint32_t>(FilterProgress().SelectedIndex()));
    });
    ResetFilter().Click([apply](auto&&,auto&&){apply(0);});
}

void MainWindow::openBook(std::string const& item, bool autoplay) {
    if (busy_ || demo_ || item.empty()) return;
    busy_=true;
    BrowserView().IsHitTestVisible(false);
    Status().Text(L"正在读取专辑…");
    Request job;
    job.action=Action::Detail;
    job.item=item;
    job.command=autoplay ? 2 : 0;
    enqueue(std::move(job));
}

void MainWindow::presentHome(Result const&) {
    if (rows_.empty() || rows_.front().progress < 0 || demo_ || offline_) return;
    featured_=rows_.front();
    rows_.erase(rows_.begin());
    ContinueTitle().Text(winrt::to_hstring(featured_->title));
    ContinueSubtitle().Text(winrt::to_hstring(featured_->subtitle));
    ContinueProgress().Value(featured_->progress);
    ContinuePlaceholder().Visibility(Visibility::Visible);
    ContinuePanel().Visibility(Visibility::Visible);
    Request job;
    job.action=Action::Thumbnail;
    job.serial=serial_;
    job.index=UINT32_MAX;
    job.item=featured_->id;
    {
        std::lock_guard lock{mutex_};
        coversPending_.push_front(std::move(job));
    }
    changed_.notify_one();
}
}
