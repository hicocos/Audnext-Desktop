#include "pch.h"
#include "MainWindow.xaml.h"
#include "Interface.h"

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
    updateMaterial();
    timeMode_=data.clock;
    if (CaptionSize().SelectedIndex()!=static_cast<int32_t>(data.caption))
        CaptionSize().SelectedIndex(static_cast<int32_t>(data.caption));
    if (!sizes) return;
    sizeHome();
    sizeAlbum(AlbumView().ActualWidth(),AlbumView().ActualHeight());
    if (!refresh) return;
    if (BrowserView().Visibility()==Visibility::Visible && !rows_.empty()) addRows(selectedBook());
    if (AlbumView().Visibility()==Visibility::Visible && !chapterMatches_.empty())
        renderChapters(chapterPage_,chosenChapter());
}

void MainWindow::layoutRail(bool force) {
    using namespace Microsoft::UI::Xaml;
    using namespace Microsoft::UI::Xaml::Controls;
    auto width=BrowserView().ActualWidth();
    auto height=BrowserView().ActualHeight();
    if (width<=0 || height<=0) return;
    const bool narrow=width<920;
    const bool dense=height<740;
    // Keep the user's explicit choice until crossing the next width breakpoint.
    if (railNarrow_!=narrow) railCompact_=narrow;
    if (!force && railNarrow_==narrow && railDense_==dense) return;
    railNarrow_=narrow;
    railDense_=dense;
    queueGlass();
    const bool folded=railCompact_;
    const auto wide=folded ? Visibility::Collapsed : Visibility::Visible;
    const auto slim=folded ? Visibility::Visible : Visibility::Collapsed;
    Sidebar().Width(folded ? 76 : 200);
    Sidebar().Padding(dense ? Thickness{14,12,14,10} : Thickness{14,16,14,12});
    RailLogo().Visibility(wide);
    RailBrand().Visibility(wide);
    RailCaption().Visibility(wide);
    RailCaption().Margin(dense ? Thickness{14,7,0,3} : Thickness{14,16,0,5});
    RailGlyph().UriSource(desk::symbol(folded ? L"menu" : L"chevron-left"));
    RailGlyph().Width(folded ? 19 : 15);
    RailGlyph().Height(folded ? 19 : 15);
    desk::tip(SidebarToggle(),folded ? L"展开侧栏" : L"收起侧栏");
    ScopeLabel().Visibility(wide);
    ScopeIndicator().Visibility(wide);
    ScopeCompact().Visibility(slim);
    ScopeButton().Padding(folded ? Thickness{0,6,0,6} : Thickness{11,8,11,8});
    ScopeButton().Margin(dense ? Thickness{3,0,3,7} : Thickness{3,0,3,12});
    RailLinks().Spacing(dense ? 1 : 3);
    Sections().Spacing(dense ? 1 : 3);
    NavListening().Margin(folded ? Thickness{0,8,0,0} : Thickness{});
    for (auto const& item : {NavHome(),NavCatalog(),DiscoverButton(),NavListening(),NavShelf(),NavDownloads(),
                              ListShortcut(),AudioFavorites(),AllNotes(),ListeningLog(),ReadingTools(),ProfileButton()}) {
        const auto stack=item.Content().as<StackPanel>();
        stack.Children().GetAt(1).Visibility(wide);
        item.Height(dense ? 33 : 39);
        item.HorizontalContentAlignment(folded ? HorizontalAlignment::Center : HorizontalAlignment::Left);
        item.Padding(folded ? Thickness{} : Thickness{14,0,14,0});
        ToolTipService::SetToolTip(item,folded ? box_value(item==ProfileButton() ? hstring(L"账号中心"):Automation::AutomationProperties::GetName(item)):nullptr);
    }
    RailSession().Orientation(folded ? Orientation::Vertical : Orientation::Horizontal);
    RailSession().Spacing(folded ? 0 : 6);
    ExitLabel().Visibility(wide);
    ExitGlyph().Visibility(slim);
    LanButton().Padding(folded ? Thickness{2,4,2,4} : Thickness{8,4,8,4});
    LanStatus().FontSize(folded ? 11 : 13);
    AccountButton().Content(box_value(hstring(folded ? L"账号" : L"最近账号")));
    desk::label(AccountButton(),L"最近账号");
}

void MainWindow::requestIdentity() {
    if (demo_ || offline_ || identityLoaded_ || LoginView().Visibility()==Visibility::Visible) return;
    Request job;
    job.action=Action::Thumbnail;
    job.operation="identity";
    job.serial=serial_;
    job.coverRank=0;
    job.index=UINT32_MAX;
    {
        std::lock_guard lock{mutex_};
        if (std::any_of(coversPending_.begin(),coversPending_.end(),[](auto const& r){return r.operation=="identity";})) return;
        coversPending_.push_front(std::move(job));
    }
    changed_.notify_one();
}

void MainWindow::showIdentity(std::string const& name,std::vector<uint8_t> const& picture) {
    if (demo_ || offline_ || LoginView().Visibility()==Visibility::Visible) return;
    identityLoaded_=true;
    if (!name.empty()) AccountLabel().Text(winrt::to_hstring(name));
    desk::label(ProfileButton(),hstring(L"账号中心 · ")+AccountLabel().Text());
    AccountPortrait().Source(nullptr);
    AccountFallback().Visibility(Visibility::Visible);
    if (!picture.empty()) showImage(AccountPortrait(),picture);
}

void MainWindow::setupShelf() {
    AccountPortrait().ImageOpened([this](auto&&,auto&&){
        if (AccountPortrait().Source()) AccountFallback().Visibility(Visibility::Collapsed);
    });
    AccountPortrait().ImageFailed([this](auto&&,auto&&){ AccountFallback().Visibility(Visibility::Visible); });
    readingShelf_=Root().DispatcherQueue().CreateTimer();
    readingShelf_.IsRepeating(false);
    readingShelf_.Tick([weak=get_weak()](auto&&,auto&&){
        if (auto self=weak.get(); self && !self->ReloadButton().IsEnabled() &&
            self->BrowserView().Visibility()==Visibility::Visible && self->EmptyPanel().Visibility()==Visibility::Collapsed)
            self->waitForShelf({});
    });
    ReturnSearch().Click([this](auto&&,auto&&){ endSearch(); });
    EditKeywords().Click([this](auto&&,auto&&){
        if (busy_ || BrowserView().Visibility()!=Visibility::Visible || composing_) return;
        SearchBox().Focus(Microsoft::UI::Xaml::FocusState::Keyboard);
        SearchBox().SelectAll();
        refreshFinder(true);
    });
    EmptyButton().Click([this](auto&&,auto&&){
        if (busy_ || BrowserView().Visibility()!=Visibility::Visible) return;
        switch (emptyIntent_) {
        case EmptyIntent::Refresh: request(0,false,true); break;
        case EmptyIntent::Catalog: if (!demo_ && !offline_) selectSection(AUD_CATALOG); break;
        case EmptyIntent::Transfers: requestPanel("transfers"); break;
        case EmptyIntent::Login: if (offline_ || demo_) logout(); break;
        case EmptyIntent::RemoveFilter:
            if (currentSection()==AUD_DOWNLOADS) localFilter_=0;
            else filters_=0;
            request(0);
            break;
        case EmptyIntent::Libraries: requestPanel("library"); break;
        case EmptyIntent::ReturnPeople: returnToPeople(); break;
        case EmptyIntent::Books:
            filters_=0;
            changeSearch(0,SearchBox().Text(),false);
            break;
        case EmptyIntent::Reset:
            if (contributor_ || searchOrigin_) { leaveSearchLayer(); break; }
            switching_=true;
            SearchBox().Text(L"");
            switching_=false;
            request(0);
            break;
        }
    });
    setupFeature();
    PreviousFeature().Click([this](auto&&,auto&&) { if (!busy_ && ReloadButton().IsEnabled()) changeFeature(-1); });
    NextFeature().Click([this](auto&&,auto&&) { if (!busy_ && ReloadButton().IsEnabled()) changeFeature(1); });
    OpenCatalog().Click([this](auto&&,auto&&) { if (!busy_) selectSection(AUD_CATALOG); });
    EditHome().Click([this](auto&&,auto&&) { if (!busy_) requestPanel("home.edit"); });
    SidebarToggle().Click([this](auto&&,auto&&) {
        if (busy_) return;
        railCompact_=!railCompact_;
        layoutRail(true);
        sizeHome();
    });
    BrowserView().SizeChanged([this](auto&&,auto&& args) {
        auto size=args.NewSize();
        if (size.Width < 1 || size.Height < 1) return;
        using namespace Microsoft::UI::Xaml;
        using Microsoft::UI::Xaml::Controls::Grid;
        const bool narrow=size.Width<880;
        layoutRail();
        layoutCatalog();
        Heading().FontSize(narrow ? 22 : 25);
        ShelfContent().Padding(narrow ? Microsoft::UI::Xaml::Thickness{14,12,14,12} :
                                     Microsoft::UI::Xaml::Thickness{24,20,24,16});
        ShelfContent().RowSpacing(size.Height < 615 ? 7 : 12);
        sizeHome();
    });
    LayoutButton().Click([this](auto&&,auto&&) {
        if (!demo_ && !busy_ && !composing_ && ReloadButton().IsEnabled())
            requestPanel("layout",grid_ ? "0" : "1",{},currentSection());
    });
    BookGrid().SizeChanged([this](auto&&,auto&&){ sizeCovers(); });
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
    auto editFirst=[this](auto&&,auto&& args) {
        if (args.Key()!=Windows::System::VirtualKey::Up || composing_ || busy_ || demo_ || selectedBook()!=0 ||
            ::GetKeyState(VK_CONTROL)<0 || ::GetKeyState(VK_MENU)<0 || ::GetKeyState(VK_SHIFT)<0) return;
        SearchBox().Focus(Microsoft::UI::Xaml::FocusState::Keyboard);
        SearchBox().SelectAll();
        args.Handled(true);
    };
    BookGrid().PreviewKeyDown(editFirst);
    BookList().PreviewKeyDown(editFirst);
    ScopeButton().Click([this](auto&&,auto&&){requestPanel("library");});
    ListShortcut().Click([this](auto&&,auto&&){requestPanel("lists");});
    AudioFavorites().Click([this](auto&&,auto&&){requestPanel("tracks");});
    ContinuePlay().Click([this](auto&&,auto&&){if(featured_ && featured_->quickPlay && ReloadButton().IsEnabled())openBook(featured_->id,true);});
    ContinueDetail().Click([this](auto&&,auto&&){if(featured_)openBook(featured_->id,false,true);});
    SearchHistory().Click([this](auto&&,auto&&) {
        if (FindPalette().Visibility()==Visibility::Visible) hideHistory();
        else showHistory(true);
    });
    SearchBox().KeyDown([this](auto&&,auto&& args) {
        if (busy_ || demo_ || composing_) return;
        if (moveInHistory(args.Key())) { args.Handled(true); return; }
        if (args.Key()==Windows::System::VirtualKey::Down) {
            args.Handled(true);
            if (ReloadButton().IsEnabled()) focusFirstResult();
            else focusResults_=true;
            return;
        }
        if (args.Key()!=Windows::System::VirtualKey::Enter) return;
        args.Handled(true);
        refreshFinder(true);
        if (contributor_) refineWorks(false);
        else changeSearch(currentSection()==AUD_DOWNLOADS ? 3 : searchMode_, SearchBox().Text(), true);
    });
    PersonBack().Click([this](auto&&,auto&&){ returnToPeople(); });
}

// A composition may include multiple changes and may also be cancelled.
// In particular, never send provisional pinyin to the site's search history.
void MainWindow::watchSearch(Microsoft::UI::Xaml::Controls::TextBox const& input, std::function<void()> const& commit) {
    input.TextCompositionStarted([this](auto&& field,auto&&) {
        composing_=field;
        beforeComposition_=field.Text();
    });
    input.TextChanging([this,commit](auto&& field,auto&&) {
        if (field!=composing_) commit();
    });
    input.TextCompositionEnded([this,commit](auto&& field,auto&&) {
        if (field!=composing_) return;
        const bool changed=field.Text()!=beforeComposition_;
        composing_=nullptr;
        beforeComposition_=L"";
        if (changed || (field==SearchBox() && searchPending_)) commit();
    });
}

void MainWindow::editSearch() {
    if (switching_ || BrowserView().Visibility()!=Visibility::Visible || composing_) return;
    if (busy_) { searchPending_=true; return; }
    searchPending_=false;
    focusResults_=false;
    hideHistory();
    if (contributor_ && winrt::to_string(SearchBox().Text()).find("://")!=std::string::npos) contributor_.reset();
    if (contributor_) { refineWorks(true); return; }
    if (SearchBox().Text().empty() && searchOrigin_) { endSearch(); return; }
    if (!SearchBox().Text().empty()) rememberSearch();
    if (!demo_ && (discovering() || (currentSection()!=AUD_CATALOG && currentSection()!=AUD_DOWNLOADS))) {
        if (SearchBox().Text().empty()) return;
        switching_=true;
        selectSection(AUD_CATALOG);
        switching_=false;
    }
    request(0,true);
}

void MainWindow::changeSearch(uint32_t mode, hstring const& term, bool submit) {
    if (busy_ || demo_ || (offline_ && mode!=3)) { searchControls(); return; }
    contributor_.reset();
    if (!term.empty()) rememberSearch();
    switching_=true;
    searchMode_=mode==256 || mode==512 ? mode : 0;
    selectSection(mode==3 ? AUD_DOWNLOADS : AUD_CATALOG);
    if (SearchBox().Text()!=term) SearchBox().Text(term);
    switching_=false;
    request(0,false,false,32u | (submit ? 1024u : 0u));
}

void MainWindow::rememberSearch() {
    if (!demo_ && !searchOrigin_) searchOrigin_=originHere();
}

void MainWindow::refineWorks(bool editing) {
    if (!contributor_) return;
    if (SearchBox().Text().empty()) {
        returning_=std::move(contributor_->works);
        contributor_->works.reset();
        if (returning_) filters_=returning_->filter;
        request(returning_ ? returning_->page:0);
    } else {
        if (!contributor_->works) contributor_->works=originHere();
        request(0,editing);
    }
}

void MainWindow::endSearch() {
    if (busy_ || !searchOrigin_ || BrowserView().Visibility()!=Visibility::Visible) return;
    focusResults_=false;
    returning_=std::move(searchOrigin_);
    searchOrigin_.reset();
    switching_=true;
    SearchBox().Text(L"");
    selectSection(returning_->section);
    filters_=returning_->filter;
    searchMode_=returning_->mode;
    localFilter_=returning_->local;
    switching_=false;
    request(returning_->page);
}

void MainWindow::focusFirstResult() {
    if (busy_ || rows_.empty() || !ReloadButton().IsEnabled()) return;
    auto select=[](auto const& list){
        list.SelectedIndex(0);
        list.ScrollIntoView(list.Items().GetAt(0));
        list.Focus(Microsoft::UI::Xaml::FocusState::Keyboard);
    };
    if (grid_) select(BookGrid());
    else select(BookList());
}

hstring MainWindow::waitingText() {
    if (!demo_ && currentSection()==AUD_CATALOG) {
        if (searchMode_==256) return L"正在查找作者…";
        if (searchMode_==512) return L"正在查找演播者…";
        if (contributor_) return L"正在查找作品…";
        return SearchBox().Text().empty() ? L"正在读取书库…":L"正在搜索书目…";
    }
    if (!demo_ && currentSection()==AUD_DOWNLOADS && !SearchBox().Text().empty())
        return L"正在搜索本机下载…";
    return SearchBox().Text().empty() ? L"正在读取书架…":L"正在搜索…";
}

void MainWindow::waitForShelf(hstring const& note) {
    EmptyPanel().Visibility(Visibility::Visible);
    ShelfProgress().Visibility(Visibility::Visible);
    ShelfProgress().IsActive(true);
    EmptyPlate().Visibility(Visibility::Collapsed);
    EmptyButton().Visibility(Visibility::Collapsed);
    EditKeywords().Visibility(Visibility::Collapsed);
    const bool catalog=!demo_ && note.empty() && (currentSection()==AUD_CATALOG ||
        (currentSection()==AUD_DOWNLOADS && !SearchBox().Text().empty()));
    setSearchArt(catalog,catalog);
    EmptyTitle().Text(waitingText());
    EmptyText().Text(note);
    EmptyText().Visibility(note.empty()?Visibility::Collapsed:Visibility::Visible);
}

void MainWindow::showShelfMessage(bool error) {
    auto show=[&](EmptyIntent action,wchar_t const* icon,hstring const& title,hstring const& info,hstring const& button) {
        emptyIntent_=action;
        readingShelf_.Stop();
        ShelfProgress().IsActive(false);
        ShelfProgress().Visibility(Visibility::Collapsed);
        EmptyIcon().UriSource(desk::symbol(icon));
        EmptyTitle().Text(title);
        EmptyText().Text(info);
        EmptyButton().Content(box_value(button));
        EmptyButton().Visibility(Visibility::Visible);
        EmptyText().Visibility(info.empty() || featured_ ? Visibility::Collapsed : Visibility::Visible);
        EmptyPlate().Visibility(featured_ ? Visibility::Collapsed : Visibility::Visible);
        EmptyPanel().Visibility(Visibility::Visible);
        const bool retryWord=!error && !SearchBox().Text().empty() && !featured_;
        EditKeywords().Visibility(retryWord ? Visibility::Visible:Visibility::Collapsed);
        setSearchArt(!error && !featured_ && (retryWord || currentSection()==AUD_CATALOG));
    };
    auto section=currentSection();
    if (error) show(EmptyIntent::Refresh,L"rotate-cw",L"书架暂时无法读取",Status().Text(),L"重新加载");
    else if ((section==AUD_DOWNLOADS && localFilter_) || (section==AUD_CATALOG && !people_ && filters_))
        show(EmptyIntent::RemoveFilter,L"filter",L"当前筛选下没有书目",
             SearchBox().Text().empty() ? L"试试放宽条件，查看其他书目。":L"保留关键词，看看其他条件下的书目。",L"清除筛选");
    else if (people_ && !SearchBox().Text().empty())
        show(EmptyIntent::Books,L"search",people_==256 ? L"没有匹配的作者":L"没有匹配的演播者",
             L"试试在书名、作者和演播信息中一起查找。",L"在书目中搜索");
    else if (!SearchBox().Text().empty()) {
        auto heading=contributor_ ? L"此人的作品中没有匹配项":section==AUD_DOWNLOADS ?
            L"本机下载中没有匹配项":L"没有找到相关书目";
        show(EmptyIntent::Reset,L"search",heading,
             section==AUD_DOWNLOADS ? L"本次仅检索本机内容。":L"可缩短关键词，或检查书名和人名的写法。",
             contributor_ ? L"查看全部作品":searchOrigin_ ? L"结束搜索":L"清空关键词");
    }
    else if (contributor_)
        show(EmptyIntent::ReturnPeople,L"library",L"暂无可听作品",L"可返回查看其他人的作品。",L"返回人物列表");
    else if (people_)
        show(EmptyIntent::Libraries,L"library",people_==256 ? L"当前书库暂无作者":L"当前书库暂无演播者",
             L"换个书库范围再试。",L"切换书库");
    else if (demo_) show(EmptyIntent::Refresh,L"library",L"暂时没有示例",L"",L"重新加载");
    else if (section==AUD_DOWNLOADS) {
        if (offline_) show(EmptyIntent::Login,L"download",L"暂无本机下载",L"登录后，可在专辑页下载整本书。",L"返回登录");
        else show(EmptyIntent::Transfers,L"download",L"暂无本机下载",L"在专辑页选择下载，之后就能在这里离线收听。",L"下载管理");
    } else if (section==AUD_CATALOG)
        show(EmptyIntent::Libraries,L"library",L"当前书库暂无书目",L"可以切换书库范围，或稍后刷新。",L"切换书库");
    else if (section==AUD_SHELF)
        show(EmptyIntent::Catalog,L"heart",L"还没有收藏",L"在书库中收藏喜欢的专辑，方便下次打开。",L"去书库看看");
    else if (section==AUD_LISTENING)
        show(EmptyIntent::Catalog,L"headphones",L"还没有在听的书",L"开始收听后，可以在这里接着听。",L"去书库看看");
    else show(EmptyIntent::Catalog,L"library",featured_?L"暂时没有其他书目":L"书架等你来填满",L"",L"去书库看看");
}

void MainWindow::displayLocalMenus() {
    using namespace Microsoft::UI::Xaml::Controls;
    const std::vector<hstring> status{L"全部下载",L"可离线收听",L"下载任务",L"需处理",L"3 天内到期",L"本机可接着听",L"本机未开始",L"本机已播至结尾"};
    const std::vector<hstring> sort{L"最近添加",L"占用空间",L"许可到期",L"书名",L"最近收听"};
    if (localFilter_>=status.size() || localOrder_>=sort.size()) return;
    auto menu=[this](auto const& labels,uint32_t active,bool sorting) {
        MenuFlyout picker;
        for (uint32_t n=0;n<labels.size();++n) {
            if (!sorting && n==4) picker.Items().Append(MenuFlyoutSeparator{});
            MenuFlyoutItem item;
            item.Text((n==active ? hstring(L"✓  "):hstring{})+labels[n]);
            item.IsEnabled(n!=active);
            item.Click([weak=get_weak(),sorting,n](auto&&,auto&&) {
                auto self=weak.get();
                if (!self || self->busy_ || self->composing_ || self->currentSection()!=AUD_DOWNLOADS ||
                    self->BrowserView().Visibility()!=Visibility::Visible || !self->ReloadButton().IsEnabled()) return;
                if (sorting) self->request(0,false,false,64u | (n==4 ? 128u:n<<4));
                else {
                    self->localFilter_=n;
                    self->request(0);
                }
            });
            picker.Items().Append(item);
        }
        return picker;
    };
    const wchar_t* names[]{L"3 天内到期",L"可接着听",L"未开始",L"已播至结尾"};
    LocalFilterText().Text(localFilter_>3 ? names[localFilter_-4]:L"更多筛选");
    LocalOrderText().Text(sort[localOrder_]);
    desk::tip(LocalFilter(),L"下载状态筛选 · "+status[localFilter_]);
    desk::tip(LocalOrder(),L"本机下载排序 · "+sort[localOrder_]);
    LocalFilter().Flyout(menu(status,localFilter_,false));
    LocalOrder().Flyout(menu(sort,localOrder_,true));
    LocalFilter().Style(desk::style(localFilter_>3 ? L"GlassActiveTool":usesGlass() ? L"GlassChoice":L"SoftAction"));
    queueGlass();
}

void MainWindow::searchControls() {
    const bool local=currentSection()==AUD_DOWNLOADS;
    const bool catalog=currentSection()==AUD_CATALOG;
    const bool link=winrt::to_string(SearchBox().Text()).find("://")!=std::string::npos;
    if (link) searchMode_=0;
    SearchHistory().Visibility(demo_ || contributor_ ? Visibility::Collapsed : Visibility::Visible);
    bool modes = !demo_ && !offline_ && !link && (catalog || (local && !SearchBox().Text().empty()));
    CatalogBar().Visibility(modes || (!demo_ && local) ? Visibility::Visible : Visibility::Collapsed);
    SearchModes().Visibility(modes && !contributor_ ? Visibility::Visible : Visibility::Collapsed);
    PersonBack().Visibility(contributor_ ? Visibility::Visible:Visibility::Collapsed);
    PersonName().Text(contributor_ ? winrt::to_hstring(contributor_->name):L"");
    if (contributor_) desk::label(PersonBack(),hstring(contributor_->mode==256 ? L"返回作者列表 · ":L"返回演播者列表 · ")+PersonName().Text());
    else desk::label(PersonBack(),L"返回人物列表");
    LocalOptions().Visibility(!demo_ && local ? Visibility::Visible : Visibility::Collapsed);
    const bool discover=discovering();
    if (discover!=discoverLabels_) {
        discoverLabels_=discover;
        const wchar_t* labels[]{L"书目",L"作者",L"演播者",L"本机"};
        const wchar_t* categories[]{L"随心听",L"还没听过",L"作者",L"演播者"};
        size_t i=0;
        for (auto const& button:{FindBooks(),FindAuthors(),FindNarrators(),FindLocal()}) {
            const hstring name(discover ? categories[i]:labels[i]);
            button.Content(box_value(name));
            desk::label(button,name);
            Microsoft::UI::Xaml::Automation::AutomationProperties::SetHelpText(button,L"");
            ++i;
        }
        desk::label(SearchModes(),discover ? L"发现分类":L"搜索范围");
    }
    ShuffleDiscovery().Visibility(discover && discoverTab_==0 ? Visibility::Visible:Visibility::Collapsed);
    selectTab(1,discover ? discoverTab_:local ? 3:searchMode_==256 ? 1:searchMode_==512 ? 2:0);
    const bool persons=catalog && searchMode_!=0;
    if (!catalog || persons || link || discover) OrderBar().Visibility(Visibility::Collapsed);
    if (local!=localProgress_) {
        localProgress_=local;
        NotStarted().Content(box_value(hstring(local ? L"可离线":L"未开始")));
        InProgress().Content(box_value(hstring(local ? L"任务":L"在听")));
        CompletedBooks().Content(box_value(hstring(local ? L"需处理":L"已听完")));
        desk::label(AnyProgress(),local ? L"全部下载":L"全部收听进度");
        desk::label(NotStarted(),local ? L"可离线收听":L"未开始");
        desk::label(InProgress(),local ? L"下载任务":L"在听");
        desk::label(CompletedBooks(),local ? L"需处理":L"已听完");
        Microsoft::UI::Xaml::Automation::AutomationProperties::SetName(ProgressModes(),
            local ? L"下载状态筛选":L"收听进度筛选");
    }
    ProgressModes().Visibility(demo_ || discover || (!local && (!catalog || persons || link)) ? Visibility::Collapsed : Visibility::Visible);
    if (local) displayLocalMenus();
    selectTab(5,local ? (localFilter_<4 ? static_cast<int>(localFilter_):-1):static_cast<int>(filters_ & 3));
    LayoutButton().Visibility(demo_ || persons ? Visibility::Collapsed : Visibility::Visible);
    const auto density=!demo_ && catalog && !persons ? Visibility::Visible : Visibility::Collapsed;
    DensityButton().Visibility(density);
    DensityLine().Visibility(density);
    if (density==Visibility::Collapsed) {
        LayoutCapsule().Background(nullptr);
        DensityButton().Flyout(nullptr);
    }
    if (!demo_) SearchBox().PlaceholderText(contributor_ ? L"在此人的作品中搜索" : local ? L"搜索本机书名、作者、演播或系列" :
        catalog && searchMode_==256 ? L"搜索作者" : catalog && searchMode_==512 ? L"搜索演播者" :
        L"搜书名、作者或粘贴书籍链接");
    layoutCatalog();
    refreshFinder();
}

void MainWindow::showOrder(uint32_t order, bool recent, bool searching) {
    ByRelevance().Visibility(searching ? Visibility::Visible : Visibility::Collapsed);
    ByRecent().Visibility(recent ? Visibility::Visible : Visibility::Collapsed);
    OrderBar().Visibility(recent || searching ? Visibility::Visible : Visibility::Collapsed);
    OrderBar().IsHitTestVisible(true);
    selectTab(2,order==0 ? 0:order==16 ? 2:1);
}

void MainWindow::openBook(std::string const& item, bool autoplay, bool banner) {
    if (busy_ || demo_ || item.empty()) return;
    if (!autoplay && currentSection()==AUD_DOWNLOADS) {
        auto found=std::find_if(rows_.begin(),rows_.end(),[&](auto const& b){return b.id==item;});
        if (found!=rows_.end() && !found->local.resolved) {
            requestPanel("transfers","title",found->title);
            return;
        }
    }
    if (autoplay && isCurrent(item)) {
        audio(Action::Control, audio_.state == 3 ? 2 : 1);
        return;
    }
    busy_=true;
    BrowserView().IsHitTestVisible(false);
    Request job;
    if (autoplay) {
        job.probe = offlineSmoke_ || siteSmoke_;
        job.query = winrt::to_string(Status().Text());
        SearchBox().IsEnabled(false);
    }
    Status().Text(autoplay ? L"正在准备播放…" : L"正在读取专辑…");
    job.action=Action::Detail;
    if (!autoplay) job.operation=banner ? "cover.banner":"cover.shelf";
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
        if (key=="favorites") return L"heart";
        if (key=="lists") return L"playlist";
        if (key=="marks") return L"bookmark";
        if (key=="history") return L"history";
        if (key=="journal") return L"clock";
        if (key=="downloads") return L"download";
        if (key=="inProgress") return L"headphones";
        if (key=="sync") return L"rotate-cw";
        if (key=="stats") return L"audio-lines";
        if (key=="discover") return L"compass";
        if (key=="playback") return L"play";
        if (key=="messages") return L"bell";
        if (key=="servers") return L"user-round";
        return L"settings";
    };
    for (auto const& link : links) {
        Button button;
        button.Style(desk::style(L"SoftAction"));
        button.Height(42);
        button.CornerRadius({11,11,11,11});
        button.HorizontalAlignment(HorizontalAlignment::Stretch);
        button.HorizontalContentAlignment(HorizontalAlignment::Center);
        button.Padding(Thickness{4,7,4,7});
        StackPanel content;
        content.Orientation(Orientation::Horizontal);
        content.Spacing(8);
        auto icon = desk::icon(glyph(link.key),17);
        icon.Foreground(desk::color(link.key == "favorites" ? 0xDD6575 : link.key == "lists" ? 0x697EC8 :
            link.key == "marks" ? 0xCE8C28 : 0x139E8B));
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
        queueGlass();
    }
}

void MainWindow::sizeHome() {
    using Microsoft::UI::Xaml::Thickness;
    const auto height = BrowserView().ActualHeight();
    const auto width = BrowserView().ActualWidth() -
        (Sidebar().Visibility() == Visibility::Visible ? Sidebar().Width() : 0);
    const auto extra=(std::max)(0.0,(static_cast<double>(style_.cover)-124)*1.23+readingSize(40)-40);
    const bool local=currentSection()==AUD_DOWNLOADS;
    const bool compact=local || (height>0 && height<615+extra);
    const bool tight=(height>0 && height<566+extra+(local?35:0)) || (width>0 && width<575);
    const auto hero = tight ? 126.0 : compact ? 154.0 : 192.0;
    ContinuePanel().Height(hero);
    BayScene().Width((std::min)(hero * 2.69565, (std::max)(width * 0.63, 230.0)));
    BayScene().Stretch(Microsoft::UI::Xaml::Media::Stretch::UniformToFill);
    ContinueCoverFrame().Width(tight ? 67 : compact ? 92 : 114);
    ContinueCoverFrame().Height(tight ? 88 : compact ? 116 : 144);
    FeatureBody().Margin(tight ? Thickness{14,0,14,0} : Thickness{24,0,24,0});
    FeatureBody().ColumnSpacing(tight ? 13 : 22);
    FeatureText().MaxWidth((std::clamp)(width * 0.46 - (tight ? 51 : 84), 210.0, 435.0));
    FeatureText().Spacing(tight ? 3 : compact ? 4 : 6);
    FeatureActions().Margin(tight || compact ? Thickness{0,2,0,0} : Thickness{0,6,0,0});
    FeatureLabel().Visibility(tight ? Visibility::Collapsed : Visibility::Visible);
    ContinueTitle().FontSize((std::min)(readingSize(tight ? 19 : compact ? 22 : 26), tight ? 21.0 : compact ? 24.0 : 31.0));
    ContinueSubtitle().FontSize((std::min)(readingSize(13), compact || tight ? 14.0 : 16.0));
    HomeStack().Spacing(compact || tight ? 6 : 12);
}

void MainWindow::presentHome(Result const& data, std::optional<SearchOrigin> const& origin) {
    if (demo_ || offline_) return;
    showHomeLinks(data.homeLinks);
    for (auto const& row : rows_) {
        if (row.group == 1) listening_.push_back(row);
        else if (row.group == 3) series_.push_back(row);
        else arrivals_.push_back(row);
    }
    // No listening history yet. Offer a real book, without fabricating progress.
    if (listening_.empty()) {
        auto& source = series_.empty() ? arrivals_ : series_;
        if (!source.empty() && (source.front().group != 0 || source.front().progress >= 0)) {
            listening_.push_back(source.front());
            source.erase(source.begin());
        }
    }
    featureIndex_ = 0;
    if (origin && !origin->feature.empty()) {
        auto it=std::find_if(listening_.begin(),listening_.end(),[&](auto const& row){ return row.id==origin->feature; });
        if (it!=listening_.end()) featureIndex_=static_cast<size_t>(it-listening_.begin());
    }
    changeFeature(0);
    switchFeed(arrivals_.empty() || (origin && origin->series), false);
    sizeHome();
}

void MainWindow::populateDownloads(std::string const& preferred) {
    if (currentSection()!=AUD_DOWNLOADS || index_ || localFilter_ || !SearchBox().Text().empty()) return;
    std::vector<Row> next;
    for (auto const& row:rows_) if (row.local.state==4 && row.quickPlay) next.push_back(row);
    std::stable_sort(next.begin(),next.end(),[](auto const& a,auto const& b) {
        if ((a.progress>0)!=(b.progress>0)) return a.progress>0;
        return a.local.played>b.local.played;
    });
    if (next.empty()) {
        if (featured_) {
            discardFeature();
            featured_.reset();
            listening_.clear();
            ContinuePanel().Visibility(Visibility::Collapsed);
            layoutCatalog();
        }
        return;
    }
    auto const keep=!preferred.empty() ? preferred : featured_ ? featured_->id:std::string{};
    auto same=std::equal(next.begin(),next.end(),listening_.begin(),listening_.end(),
        [](auto const& a,auto const& b) {return a.id==b.id;});
    listening_=std::move(next);
    const auto pos=std::find_if(listening_.begin(),listening_.end(),[&](auto const& row){return row.id==keep;});
    featureIndex_=pos==listening_.end()?0:static_cast<size_t>(pos-listening_.begin());
    auto const& target=listening_[featureIndex_];
    if (same && featured_ && featured_->id==target.id) {
        const bool changed=featured_->progress!=target.progress || featured_->subtitle!=target.subtitle ||
            featured_->local.due!=target.local.due;
        featured_=target;
        if (changed) {
            FeatureTag().Text(target.local.due ? L"离线收听  ·  许可即将到期":target.progress>0 ? L"本机接着听":L"离线随身听");
            updateBookActions(true);
        }
    } else {
        sizeHome();
        changeFeature(0);
        layoutCatalog();
    }
}

void MainWindow::changeFeature(int step) {
    if (listening_.empty() || (currentSection() != AUD_HOME && currentSection()!=AUD_DOWNLOADS)) return;
    const auto count = listening_.size();
    featureIndex_ = (featureIndex_ + (step < 0 ? count - 1 : step > 0 ? 1 : 0)) % count;
    featured_ = listening_[featureIndex_];
    const auto& book = *featured_;
    FeatureTag().Text(book.local.state==4 ? (book.local.due ? L"离线收听  ·  许可即将到期":book.progress>0 ? L"本机接着听":L"离线随身听") :
        book.group == 3 ? L"系列续听" : book.group == 2 ? L"最近上架" : L"接着听");
    FeatureCounter().Text(hstring(std::to_wstring(featureIndex_ + 1) + L" / " + std::to_wstring(count)));
    FeatureSwitch().Visibility(count > 1 ? Visibility::Visible : Visibility::Collapsed);
    ContinuePlay().Visibility(book.quickPlay ? Visibility::Visible : Visibility::Collapsed);
    ContinueTitle().Text(winrt::to_hstring(book.title));
    updateBookActions(true);
    ContinuePanel().Visibility(Visibility::Visible);
    featureMotion(step);
}

void MainWindow::switchFeed(bool series, bool refresh) {
    if (currentSection() != AUD_HOME) return;
    seriesPage_ = series && !series_.empty();
    rows_ = seriesPage_ ? series_ : arrivals_;
    HomeHeading().Visibility(Visibility::Visible);
    HomeShelfTitle().Text(seriesPage_ ? L"系列续听" : rows_.empty() || !rows_.front().group ? L"我的书架" : L"最近上架");
    const bool both=!arrivals_.empty() && !series_.empty();
    HomeShelfTitle().Visibility(both ? Visibility::Collapsed:Visibility::Visible);
    FeedStrip().Visibility(both ? Visibility::Visible:Visibility::Collapsed);
    RecentFeed().Content(box_value(hstring(!arrivals_.empty() && !arrivals_.front().group ? L"我的书架":L"最近上架")));
    selectTab(0,seriesPage_ ? 1:0,refresh);
    if (refresh) {
        covers_.clear();
        addRows();
    }
}

void MainWindow::loadFeatured() {
    if (!featured_) return;
    Request job;
    job.action=Action::Thumbnail;
    job.serial=serial_;
    job.index=UINT32_MAX;
    job.coverRank=0;
    job.item=featured_->id;
    {
        std::lock_guard lock{mutex_};
        if (std::any_of(coversPending_.begin(),coversPending_.end(),[&](auto const& old) {
            return old.serial==serial_ && old.item==job.item;
        })) return;
        coversPending_.push_front(std::move(job));
    }
    changed_.notify_one();
}
}
