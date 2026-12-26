#include "pch.h"
#include "MainWindow.xaml.h"
#if __has_include("MainWindow.g.cpp")
#include "MainWindow.g.cpp"
#endif

namespace winrt::Audnext::implementation {
MainWindow::MainWindow() {
    InitializeComponent();
    smoke_ = std::wstring_view(GetCommandLineW()).ends_with(L" --smoke");

    // Coalesce typing while the in-memory shelf is being indexed. Only this
    // worker owns Rust handles, including all page and shelf destruction.
    worker_ = std::jthread([this, weak = get_weak(), ui = BookList().DispatcherQueue()](std::stop_token stop) {
        winrt::init_apartment();
        std::unique_ptr<AudShelf, decltype(&aud_shelf_free)> shelf{aud_shelf_demo(100000), aud_shelf_free};
        while (!stop.stop_requested()) {
            std::unique_lock lock{mutex_};
            if (!changed_.wait(lock, stop, [this] { return pending_.has_value(); })) break;
            auto job = std::move(*pending_);
            pending_.reset();
            lock.unlock();

            auto result = search(shelf.get(), job);
            if (!ui.TryEnqueue([weak, job = std::move(job), result = std::move(result)] {
                if (auto window = weak.get()) window->display(job, result);
            })) break;
        }
        winrt::uninit_apartment();
    });

    SearchBox().TextChanged([this](auto&&, auto&&) { request(0); });
    Previous().Click([this](auto&&, auto&&) { if (offset_ >= pageSize) request(offset_ - pageSize); });
    Next().Click([this](auto&&, auto&&) { request(offset_ + pageSize); });
    if (smoke_) SearchBox().Text(L"森林");
    request(0);
}

void MainWindow::request(uint32_t offset) {
    Previous().IsEnabled(false);
    Next().IsEnabled(false);
    if (serial_ != 0) Status().Text(L"正在检索…");
    Request job{++serial_, winrt::to_string(SearchBox().Text()), offset};
    {
        std::lock_guard lock{mutex_};
        pending_ = std::move(job);
    }
    changed_.notify_one();
}

MainWindow::Result MainWindow::search(AudShelf* shelf, Request const& job) {
    Result result;
    std::unique_ptr<AudPage, decltype(&aud_page_free)> page{
        shelf ? aud_search(shelf, job.query.c_str(), job.offset, pageSize + 1) : nullptr,
        aud_page_free};
    if (!page) {
        result.failed = true;
        return result;
    }
    auto count = aud_page_len(page.get());
    result.more = count > pageSize;
    for (uint32_t i = 0; i < count && i < pageSize; ++i) {
        result.rows.push_back(std::string(aud_page_title(page.get(), i)) + "\n" +
                              aud_page_author(page.get(), i));
    }
    return result;
}

void MainWindow::display(Request const& job, Result const& result) {
    if (job.serial != serial_) return;

    offset_ = job.offset;
    auto items = winrt::single_threaded_observable_vector<Windows::Foundation::IInspectable>();
    for (auto const& row : result.rows) items.Append(winrt::box_value(winrt::to_hstring(row)));
    BookList().ItemsSource(items);
    if (!result.rows.empty()) BookList().ScrollIntoView(items.GetAt(0));
    Previous().IsEnabled(offset_ > 0);
    Next().IsEnabled(result.more);

    if (result.failed) {
        Status().Text(L"无法读取演示书架");
    } else if (result.rows.empty()) {
        Status().Text(L"未找到匹配的书目");
    } else {
        Status().Text(L"第 " + std::to_wstring(offset_ + 1) + L" – " +
                      std::to_wstring(offset_ + result.rows.size()) + L" 本");
    }
    if (smoke_) {
        bool ok = !result.failed && BookList().Items().Size() > 0 && job.query == "森林";
        if (!ok) ExitProcess(2);
        Close();
    }
}
}
