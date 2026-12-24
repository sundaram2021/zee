use super::*;

pub(super) enum Source {
    Folder(PathBuf),
    New(PathBuf, String),
    Clone(PathBuf, String),
}
#[cfg(windows)]
fn choose(title: &str) -> Result<Option<PathBuf>> {
    let owner = app::first_window().map(|w| w.raw_handle() as *mut _);
    windows_folder(title, owner, true)
}

#[cfg(all(windows, test))]
#[test]
fn windows_creates_native_folder_picker() -> Result<()> {
    windows_folder("Choose a folder", None, false)?;
    Ok(())
}

#[cfg(windows)]
fn windows_folder(
    title: &str,
    owner: Option<*mut std::ffi::c_void>,
    show: bool,
) -> Result<Option<PathBuf>> {
    use windows::{
        Win32::{
            Foundation::{ERROR_CANCELLED, HWND},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
                IFileOpenDialog, SIGDN_FILESYSPATH,
            },
        },
        core::{HRESULT, HSTRING},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: Only constructed after successful initialization on this thread.
            unsafe { CoUninitialize() }
        }
    }
    let owner = owner.map(HWND);
    // SAFETY: Run on the window thread. COM objects drop before Apartment,
    // and the shell-allocated UTF-16 path is copied before it is freed.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        )?;
        dialog.SetTitle(&HSTRING::from(title))?;
        if !show {
            let flags = FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            ensure!(
                (dialog.GetOptions()? & flags) == flags,
                "Missing folder picker options"
            );
            return Ok(None);
        }
        if let Err(e) = dialog.Show(owner) {
            if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(e.into());
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(PathBuf::from(text?)))
    }
}

#[cfg(not(windows))]
fn choose(title: &str) -> Result<Option<PathBuf>> {
    let mut picker =
        fltk::dialog::NativeFileChooser::new(fltk::dialog::NativeFileChooserType::BrowseDir);
    picker.set_title(title);
    picker.show();
    let dir = picker.filename();
    Ok((!dir.as_os_str().is_empty()).then_some(dir))
}

pub(super) fn open(u: &mut Ui) -> Result<()> {
    if u.ready_to_leave()?
        && let Some(dir) = choose("Open a trusted local folder")?
    {
        u.open_project(Source::Folder(dir));
    }
    Ok(())
}
pub(super) fn create(u: &mut Ui) -> Result<()> {
    if u.ready_to_leave()?
        && let Some(name) = ask("New project name", "")
        && let Some(parent) = choose("Create the project inside this folder")?
    {
        u.open_project(Source::New(parent, name));
    }
    Ok(())
}
pub(super) fn clone(u: &mut Ui) -> Result<()> {
    if u.ready_to_leave()?
        && let Some(input) = ask("Trusted GitHub repository · owner/repo or clone URL", "")
        && let Some(parent) = choose("Clone into a new project under this folder")?
    {
        u.open_project(Source::Clone(parent, input));
    }
    Ok(())
}

impl Ui {
    pub(super) fn open_project(&mut self, source: Source) {
        harness::opencode::release_async();
        let home = self.home.clone();
        self.busy = true;
        self.page = Page::Setup;
        self.preferences = false;
        self.redraw = true;
        let stop = Stop::default();
        self.notice = match &source {
            Source::Folder(_) => "Opening folder…",
            Source::New(_, _) => "Creating project…",
            Source::Clone(_, _) => {
                self.opening = Some(stop.clone());
                "Cloning from GitHub…"
            }
        }
        .into();
        thread::spawn(move || {
            let result = (|| -> Result<_> {
                let repo = match source {
                    Source::Folder(path) => Repo::open(&path, &home)?,
                    Source::New(parent, name) => workspace::new_project(&parent, &name, &home)?,
                    Source::Clone(parent, input) => {
                        workspace::clone_github(&parent, &input, &home, &stop)?
                    }
                };
                let (chats, warning) = repo.chat_list_with_warning()?;
                Ok((repo, chats, warning))
            })();
            post(move |u| {
                u.opening = None;
                u.busy = false;
                u.redraw = true;
                if result.is_err() && stop.load(Ordering::Acquire) {
                    u.notice = "Clone cancelled".into();
                    return Ok(());
                }
                let (repo, chats, warning) = match result {
                    Ok(r) => r,
                    Err(e) => {
                        u.notice = format!("{e:#}");
                        return Err(e);
                    }
                };
                u.install(repo, chats)?;
                u.notice = warning;
                u.start()
            })
        });
    }
    pub(super) fn is_local(&self) -> bool {
        self.repo.as_ref().is_some_and(|r| r.local)
    }
    pub(super) fn editor_root(&self) -> Result<PathBuf> {
        let repo = self.repo()?;
        if repo.local {
            ensure!(
                repo.root.canonicalize()? == repo.root,
                "The project moved. Reopen it first."
            );
            Ok(repo.root)
        } else {
            repo.checked(&self.active()?)
        }
    }
    pub(super) fn begin_git(&mut self, input: Option<String>, page: Page) -> Result<()> {
        self.saved()?;
        let repo = self.repo()?;
        if !confirm(
            &format!(
                "Set up Git for this project?\n\n{}\n\nChats use separate worktrees. Review files before the first local commit. Nothing is published.",
                repo.root.display()
            ),
            "Set up Git",
        ) {
            return Ok(());
        }
        self.busy = true;
        self.redraw = true;
        self.notice = "Checking project files…".into();
        thread::spawn(move || {
            let result = repo.initial_files();
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                u.notice.clear();
                let files = result?;
                if !files.is_empty() && !sheet::first_commit(&files) {
                    u.notice = "Git initialized. No files staged or committed.".into();
                    return Ok(());
                }
                u.busy = true;
                u.notice = "Creating first local commit…".into();
                let home = u.home.clone();
                thread::spawn(move || {
                    let result = repo
                        .initialize(&files)
                        .and_then(|_| Repo::open(&repo.root, &home));
                    post(move |u| {
                        u.busy = false;
                        u.redraw = true;
                        u.notice.clear();
                        let repo = result?;
                        ensure!(!repo.local, "Reopen the folder to load the new branch");
                        let chats = repo.chat_list()?;
                        let draft = if page != Page::Chat {
                            Some(u.draft.text())
                        } else {
                            None
                        };
                        u.install(repo, chats)?;
                        if let Some(text) = draft {
                            u.draft.set_text(&text);
                        }
                        u.start()?;
                        u.prepare_chat(input, page, false)
                    })
                });
                Ok(())
            })
        });
        Ok(())
    }
}
