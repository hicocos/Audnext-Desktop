#include "pch.h"
#include "MainWindow.xaml.h"

namespace winrt::Audnext::implementation {
using Microsoft::UI::Xaml::Visibility;

void MainWindow::rememberDisplay(int32_t kind, uint32_t value) {
    if (demo_ || LoginView().Visibility() == Visibility::Visible) return;
    Request job;
    job.action=Action::Display;
    job.command=kind;
    job.index=value;
    enqueue(std::move(job));
}

void MainWindow::applyStyle(AudDisplay data, bool refresh) {
    bool sizes = style_.percent != data.percent || style_.cover != data.cover;
    if (style_.theme != data.theme) {
        using Microsoft::UI::Xaml::ElementTheme;
        Root().RequestedTheme(data.theme==1 ? ElementTheme::Light :
                              data.theme==2 ? ElementTheme::Dark : ElementTheme::Default);
    }
    style_=data;
    timeMode_=data.clock;
    if (CaptionSize().SelectedIndex()!=static_cast<int32_t>(data.caption))
        CaptionSize().SelectedIndex(static_cast<int32_t>(data.caption));
    if (!sizes) return;
    const bool compact=AlbumView().ActualHeight() > 0 && AlbumView().ActualHeight() < 600;
    ContinueTitle().FontSize((std::min)(readingSize(22),30.0));
    ContinueSubtitle().FontSize((std::min)(readingSize(13),17.0));
    AlbumTitle().FontSize((std::min)(readingSize(compact ? 20 : 28), compact ? 25.0 : 36.0));
    Summary().FontSize(readingSize(14));
    Credits().FontSize((std::min)(readingSize(14),18.0));
    if (!refresh) return;
    if (BrowserView().Visibility()==Visibility::Visible && !rows_.empty()) addRows(selectedBook());
    if (AlbumView().Visibility()==Visibility::Visible && !chapterMatches_.empty())
        renderChapters(chapterPage_,chosenChapter());
}

void MainWindow::setupShelf() {
    EditHome().Click([this](auto&&,auto&&) { if (!busy_) requestPanel("home.edit"); });
    SidebarToggle().Click([this](auto&&,auto&&) {
        if (busy_) return;
        Sidebar().Visibility(Sidebar().Visibility()==Visibility::Visible ? Visibility::Collapsed : Visibility::Visible);
    });
    BrowserView().SizeChanged([this](auto&&,auto&& args) {
        auto size=args.NewSize();
        if (size.Width < 1 || size.Height < 1) return;
        using namespace Microsoft::UI::Xaml;
        using Microsoft::UI::Xaml::Controls::Grid;
        const bool narrow=size.Width<880;
        const bool folded=size.Width<790;
        const bool firstFold=SidebarToggle().Visibility()!=Visibility::Visible;
        if (!folded || firstFold) Sidebar().Visibility(folded ? Visibility::Collapsed : Visibility::Visible);
        SidebarToggle().Visibility(folded ? Visibility::Visible : Visibility::Collapsed);
        Heading().Visibility(folded ? Visibility::Collapsed : Visibility::Visible);
        HeadingWidth().Width(folded ? GridLength{42,GridUnitType::Pixel} : GridLength{1,GridUnitType::Star});
        SearchWidth().MaxWidth(folded ? 910 : 325);
        Grid::SetColumnSpan(Status(),narrow ? 2 : 1);
        Grid::SetColumnSpan(Pager(),narrow ? 2 : 1);
        Grid::SetColumn(Pager(),narrow ? 0 : 1);
        Grid::SetRow(Pager(),narrow ? 1 : 0);
        Status().Margin(narrow ? Thickness{0,0,0,5} : Thickness{0,0,0,0});
        Pager().Spacing(narrow ? 4 : 7);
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
    auto playSelected = [this] {
        auto row = selectedBook();
        if (!busy_ && !demo_ && !people_ && ReloadButton().IsEnabled() &&
            BrowserView().Visibility()==Visibility::Visible && LibraryOverlay().Visibility()!=Visibility::Visible &&
            row>=0 && static_cast<size_t>(row)<rows_.size() && rows_[row].quickPlay)
            openBook(rows_[row].id,true);
    };
    PlaySelected().Click([playSelected](auto&&,auto&&) { playSelected(); });
    auto enter = [this,playSelected](auto&&,auto&& args) {
        if (args.Key()==Windows::System::VirtualKey::Enter && selectedBook()>=0) {
            args.Handled(true);
            if (::GetKeyState(VK_CONTROL) < 0) playSelected();
            else openAlbum();
        }
    };
    BookGrid().KeyDown(enter);
    BookList().KeyDown(enter);
    ScopeButton().Click([this](auto&&,auto&&){requestPanel("library");});
    ListShortcut().Click([this](auto&&,auto&&){requestPanel("lists");});
    AudioFavorites().Click([this](auto&&,auto&&){requestPanel("tracks");});
    ContinueCover().ImageOpened([weak=get_weak()](auto&&,auto&&) {
        if (auto window=weak.get(); window && window->featured_)
            window->ContinuePlaceholder().Visibility(Visibility::Collapsed);
    });
    ContinuePlay().Click([this](auto&&,auto&&){if(featured_)openBook(featured_->id,true);});
    ContinueDetail().Click([this](auto&&,auto&&){if(featured_)openBook(featured_->id,false);});
    auto find = [this](uint32_t mode) { changeSearch(mode, SearchBox().Text(), false); };
    FindBooks().Click([find](auto&&,auto&&){find(0);});
    FindAuthors().Click([find](auto&&,auto&&){find(256);});
    FindNarrators().Click([find](auto&&,auto&&){find(512);});
    FindLocal().Click([find](auto&&,auto&&){find(3);});
    SearchHistory().Click([this](auto&&,auto&&) {
        requestPanel("search.history",{},{},currentSection()==AUD_DOWNLOADS ? 1 : 0);
    });
    SearchBox().KeyDown([this](auto&&,auto&& args) {
        if (args.Key()!=Windows::System::VirtualKey::Enter || busy_ || demo_) return;
        args.Handled(true);
        changeSearch(currentSection()==AUD_DOWNLOADS ? 3 : searchMode_, SearchBox().Text(), true);
    });
    LocalFilter().SelectionChanged([this](auto&&, auto&&) {
        auto selected = LocalFilter().SelectedIndex();
        if (showingLocal_ || busy_ || currentSection()!=AUD_DOWNLOADS || selected<0) return;
        localFilter_ = static_cast<uint32_t>(selected);
        request(0);
    });
    LocalOrder().SelectionChanged([this](auto&&, auto&&) {
        auto selected = LocalOrder().SelectedIndex();
        if (showingLocal_ || busy_ || currentSection()!=AUD_DOWNLOADS || selected<0) return;
        request(0,false,false,64u | (selected==4 ? 128u : static_cast<uint32_t>(selected)<<4));
    });
    CatalogFilters().Opening([this](auto&&,auto&&) {
        FilterProgress().SelectedIndex(static_cast<int>(filters_&3));
    });
    auto apply=[this](uint32_t options) {
        if (busy_) return;
        CatalogFilters().Hide();
        filters_ = options;
        searchMode_ = 0;
        switching_ = true;
        if (currentSection()==AUD_DOWNLOADS) SearchBox().Text(L"");
        selectSection(AUD_CATALOG);
        switching_ = false;
        request(0,false,true);
    };
    ApplyFilter().Click([this,apply](auto&&,auto&&) {
        if (FilterProgress().SelectedIndex()>=0)
            apply(static_cast<uint32_t>(FilterProgress().SelectedIndex()));
    });
    ResetFilter().Click([apply](auto&&,auto&&){apply(0);});
    auto choose = [this](uint32_t code) {
        if (!busy_ && currentSection()==AUD_CATALOG) request(0,false,true,64u | code);
    };
    ByRelevance().Click([choose](auto&&,auto&&){choose(0);});
    ByTitle().Click([choose](auto&&,auto&&){choose(4);});
    ByRecent().Click([choose](auto&&,auto&&){choose(16);});
}

void MainWindow::changeSearch(uint32_t mode, hstring const& term, bool submit) {
    if (busy_ || demo_ || (offline_ && mode!=3)) { searchControls(); return; }
    switching_=true;
    searchMode_=mode==256 || mode==512 ? mode : 0;
    selectSection(mode==3 ? AUD_DOWNLOADS : AUD_CATALOG);
    if (SearchBox().Text()!=term) SearchBox().Text(term);
    switching_=false;
    request(0,false,false,32u | (submit ? 1024u : 0u));
}

void MainWindow::searchControls() {
    const bool local=currentSection()==AUD_DOWNLOADS;
    const bool catalog=currentSection()==AUD_CATALOG;
    const bool link=winrt::to_string(SearchBox().Text()).find("://")!=std::string::npos;
    if (link) searchMode_=0;
    SearchHistory().Visibility(demo_ ? Visibility::Collapsed : Visibility::Visible);
    bool modes = !demo_ && !offline_ && !link && (catalog || (local && !SearchBox().Text().empty()));
    CatalogBar().Visibility(modes || (!demo_ && local) ? Visibility::Visible : Visibility::Collapsed);
    SearchModes().Visibility(modes ? Visibility::Visible : Visibility::Collapsed);
    LocalOptions().Visibility(!demo_ && local ? Visibility::Visible : Visibility::Collapsed);
    FindBooks().IsChecked(catalog && searchMode_==0);
    FindAuthors().IsChecked(catalog && searchMode_==256);
    FindNarrators().IsChecked(catalog && searchMode_==512);
    FindLocal().IsChecked(local);
    const bool persons=catalog && searchMode_!=0;
    if (!catalog || persons || link) OrderBar().Visibility(Visibility::Collapsed);
    FilterButton().Visibility(demo_ || offline_ || local || currentSection()==AUD_LISTENING || persons || link ? Visibility::Collapsed : Visibility::Visible);
    LayoutButton().Visibility(demo_ || persons ? Visibility::Collapsed : Visibility::Visible);
    if (!demo_) SearchBox().PlaceholderText(local ? L"搜索本机书名、作者、演播或系列" :
        catalog && searchMode_==256 ? L"搜索作者" : catalog && searchMode_==512 ? L"搜索演播者" :
        L"搜书名、作者或粘贴书籍链接");
}

void MainWindow::showOrder(uint32_t order, bool recent, bool searching) {
    ByRelevance().Visibility(searching ? Visibility::Visible : Visibility::Collapsed);
    ByRecent().Visibility(recent ? Visibility::Visible : Visibility::Collapsed);
    ByRelevance().IsChecked(order==0);
    ByTitle().IsChecked(order==4);
    ByRecent().IsChecked(order==16);
    OrderBar().Visibility(recent || searching ? Visibility::Visible : Visibility::Collapsed);
    OrderBar().IsHitTestVisible(true);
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

void MainWindow::showHomeLinks(std::vector<PanelCommand> const& links) {
    using namespace Microsoft::UI::Xaml;
    using namespace Microsoft::UI::Xaml::Controls;
    auto grid=HomeButtons();
    grid.Children().Clear();
    grid.ColumnDefinitions().Clear();
    HomeShortcuts().Visibility(links.empty() ? Visibility::Collapsed : Visibility::Visible);
    auto glyph=[](std::string const& key) {
        if (key=="favorites") return L"\xEB51";
        if (key=="lists") return L"\xE8FD";
        if (key=="marks") return L"\xE8A4";
        if (key=="history") return L"\xE81C";
        if (key=="journal") return L"\xE787";
        if (key=="downloads") return L"\xE896";
        if (key=="inProgress") return L"\xE7F6";
        if (key=="sync") return L"\xE895";
        if (key=="stats") return L"\xE9D9";
        if (key=="discover") return L"\xE721";
        if (key=="playback") return L"\xE768";
        if (key=="messages") return L"\xE715";
        if (key=="servers") return L"\xE77B";
        return L"\xE713";
    };
    for (auto const& link : links) {
        Button button;
        button.HorizontalAlignment(HorizontalAlignment::Stretch);
        button.HorizontalContentAlignment(HorizontalAlignment::Center);
        button.Padding(Thickness{4,7,4,7});
        StackPanel content;
        content.Orientation(Orientation::Horizontal);
        content.Spacing(8);
        FontIcon icon;
        icon.Glyph(glyph(link.key));
        icon.FontSize(16);
        TextBlock label;
        label.Text(winrt::to_hstring(link.label));
        content.Children().Append(icon);
        content.Children().Append(label);
        button.Content(content);
        Grid::SetColumn(button,static_cast<int32_t>(grid.ColumnDefinitions().Size()));
        grid.ColumnDefinitions().Append(ColumnDefinition{});
        button.Click([this,link](auto&&,auto&&) {
            if (busy_ || demo_ || offline_ || currentSection()!=AUD_HOME) return;
            if (link.action=="section") selectSection(static_cast<int>(link.arg));
            else requestPanel(link.action,{},{},link.arg);
        });
        grid.Children().Append(button);
    }
}

void MainWindow::presentHome(Result const& data) {
    if (!demo_ && !offline_) showHomeLinks(data.homeLinks);
    if (rows_.empty() || rows_.front().progress < 0 || demo_ || offline_) return;
    featured_=rows_.front();
    rows_.erase(rows_.begin());
    ContinuePlay().IsEnabled(featured_->quickPlay);
    ContinueTitle().Text(winrt::to_hstring(featured_->title));
    ContinueSubtitle().Text(winrt::to_hstring(featured_->subtitle));
    ContinueProgress().Value(featured_->progress);
    ContinuePlaceholder().Visibility(Visibility::Visible);
    ContinuePanel().Visibility(Visibility::Visible);
    loadFeatured();
}
void MainWindow::loadFeatured() {
    if (!featured_) return;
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
