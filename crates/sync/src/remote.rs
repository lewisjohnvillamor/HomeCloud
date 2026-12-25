//! The server's side, over WebDAV.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use reqwest::{header, Method, StatusCode, Url};
use tokio::io::AsyncWriteExt;

use crate::plan::Remote;

const DAV: &str = "DAV:";
/// Folders asked about at once.
const AT_ONCE: usize = 8;

pub struct Server {
    client: reqwest::Client,
    /// Ends with a slash.
    root: Url,
    name: String,
    password: String,
}

/// Everything under the folder being synced.
#[derive(Debug, Default)]
pub struct Tree {
    pub files: BTreeMap<String, Remote>,
    pub folders: BTreeSet<String>,
}

/// What became of a change that depends on nothing else having happened.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(String),
    /// The server's copy is no longer the one this was based on.
    Changed,
}

fn names(url: &Url) -> Result<Vec<String>> {
    url.path()
        .split('/')
        .filter(|name| !name.is_empty())
        .map(|name| {
            Ok(percent_encoding::percent_decode_str(name)
                .decode_utf8()?
                .into_owned())
        })
        .collect()
}

impl Server {
    pub fn new(address: &str, name: String, password: String) -> Result<Self> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut root = Url::parse(address).context("the server address is not valid")?;
        ensure!(
            matches!(root.scheme(), "http" | "https") && root.has_host(),
            "the server address should start with http:// or https://"
        );
        ensure!(
            root.path().contains("/dav/"),
            "the server address should be a library or a folder in it, such as https://home.example/dav/Home/Documents"
        );
        if !root.path().ends_with('/') {
            root.set_path(&format!("{}/", root.path()));
        }
        Ok(Self {
            client: reqwest::Client::builder()
                // Credentials go to the address given and nowhere else.
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(20))
                // Silence, not total time: a large file may take hours.
                .read_timeout(std::time::Duration::from_secs(600))
                .build()?,
            root,
            name,
            password,
        })
    }

    fn at(&self, path: &str) -> Url {
        let mut url = self.root.clone();
        {
            let mut segments = url.path_segments_mut().expect("http addresses have paths");
            segments.pop_if_empty();
            segments.extend(path.split('/').filter(|name| !name.is_empty()));
        }
        url
    }

    fn request(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(
                Method::from_bytes(method.as_bytes()).expect("a valid method"),
                self.at(path),
            )
            .basic_auth(&self.name, Some(&self.password))
    }

    /// The whole tree, or an error. Never part of it: a folder left out
    /// because it could not be read would look like one that was deleted.
    pub async fn tree(&self) -> Result<Tree> {
        let mut tree = Tree::default();
        let mut waiting = vec![String::new()];
        let mut asking = FuturesUnordered::new();
        loop {
            while asking.len() < AT_ONCE {
                let Some(folder) = waiting.pop() else { break };
                asking.push(self.folder(folder));
            }
            let Some(listed) = asking.next().await else {
                return Ok(tree);
            };
            let (files, folders) = listed?;
            tree.files.extend(files);
            for folder in folders {
                waiting.push(folder.clone());
                tree.folders.insert(folder);
            }
        }
    }

    async fn folder(&self, folder: String) -> Result<(Vec<(String, Remote)>, Vec<String>)> {
        let response = self
            .request("PROPFIND", &folder)
            .header("depth", "1")
            .send()
            .await
            .context("the server could not be reached")?;
        match response.status() {
            StatusCode::MULTI_STATUS => {}
            StatusCode::UNAUTHORIZED => {
                bail!("the server did not accept the name and device password")
            }
            StatusCode::NOT_FOUND if folder.is_empty() => {
                bail!("that folder does not exist on the server; create it first")
            }
            status => bail!("the server answered {status} when asked what is in “{folder}”"),
        }
        let text = response.text().await?;
        let document = roxmltree::Document::parse(&text)
            .context("the server's answer could not be read; is that address HomeCloud's?")?;

        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in document
            .descendants()
            .filter(|node| node.has_tag_name((DAV, "response")))
        {
            let value = |name: &str| {
                entry
                    .descendants()
                    .find(|node| node.has_tag_name((DAV, name)))
                    .and_then(|node| node.text())
            };
            let path = self.relative(value("href").context("an entry without an address")?)?;
            if path == folder {
                continue;
            }
            let is_folder = entry
                .descendants()
                .any(|node| node.has_tag_name((DAV, "collection")));
            if is_folder {
                folders.push(path);
            } else {
                let etag = value("getetag")
                    .context("a file without an etag")?
                    .to_owned();
                files.push((
                    path,
                    Remote {
                        modified_ns: time_in(&etag),
                        size: value("getcontentlength").unwrap_or("0").parse()?,
                        etag,
                    },
                ));
            }
        }
        Ok((files, folders))
    }

    pub async fn is_empty(&self, folder: &str) -> Result<bool> {
        let (files, folders) = self.folder(folder.to_owned()).await?;
        Ok(files.is_empty() && folders.is_empty())
    }

    /// An address the server gave, as a path within the synced folder.
    fn relative(&self, href: &str) -> Result<String> {
        let url = self.root.join(href)?;
        // Compared as names: this address and the server's may write one
        // name differently, `Ada's` and `Ada%27s`.
        let (names, root) = (names(&url)?, names(&self.root)?);
        let names = names
            .strip_prefix(root.as_slice())
            .with_context(|| format!("the server named something outside the folder: {href}"))?;
        for name in names {
            // It becomes a path on this computer, so it is not trusted to
            // be only a name. A backslash is only a letter, except on
            // Windows, where such a file is left alone.
            ensure!(
                name != "." && name != ".." && !name.contains(['/', '\0']),
                "the server named a file this computer cannot have: {name:?}"
            );
        }
        Ok(names.join("/"))
    }

    pub async fn make_folder(&self, path: &str) -> Result<()> {
        let status = self.request("MKCOL", path).send().await?.status();
        // 405 is that it is there already, which is what was wanted.
        ensure!(
            status == StatusCode::CREATED || status == StatusCode::METHOD_NOT_ALLOWED,
            "the server answered {status} when making the folder “{path}”"
        );
        Ok(())
    }

    pub async fn upload(
        &self,
        path: &str,
        from: &Path,
        size: u64,
        modified_ns: i128,
        replacing: Option<&str>,
    ) -> Result<Outcome> {
        let file = tokio::fs::File::open(from).await?;
        let request = self
            .request("PUT", path)
            .header(header::CONTENT_LENGTH, size)
            // To the nanosecond: see `sent_time` in the server.
            .header(
                "x-oc-mtime",
                format!(
                    "{}.{:09}",
                    modified_ns.max(0) / 1_000_000_000,
                    modified_ns.max(0) % 1_000_000_000
                ),
            )
            .body(reqwest::Body::wrap_stream(
                tokio_util::io::ReaderStream::new(tokio::io::AsyncReadExt::take(file, size)),
            ));
        let request = match replacing {
            Some(etag) => request.header(header::IF_MATCH, etag),
            None => request.header(header::IF_NONE_MATCH, "*"),
        };
        let response = request.send().await?;
        match response.status() {
            StatusCode::CREATED | StatusCode::NO_CONTENT => Ok(Outcome::Done(
                response
                    .headers()
                    .get(header::ETAG)
                    .and_then(|etag| etag.to_str().ok())
                    .context("the server did not say which version it saved")?
                    .to_owned(),
            )),
            StatusCode::PRECONDITION_FAILED => Ok(Outcome::Changed),
            StatusCode::LOCKED => bail!("it is open in another program on the server"),
            status => bail!("the server answered {status}"),
        }
    }

    /// Fetches a file, and says which version it turned out to be.
    pub async fn download(&self, path: &str, to: &Path) -> Result<Outcome> {
        let response = self.request("GET", path).send().await?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(Outcome::Changed),
            status => bail!("the server answered {status}"),
        }
        let etag = response
            .headers()
            .get(header::ETAG)
            .and_then(|etag| etag.to_str().ok())
            .context("the server did not say which version it sent")?
            .to_owned();
        let expected = response.content_length();

        let mut file = tokio::fs::File::create(to).await?;
        let mut received = 0u64;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            received += chunk.len() as u64;
            file.write_all(&chunk).await?;
        }
        // On the disk before it takes the place of anything.
        file.sync_all().await?;
        ensure!(
            expected.is_none_or(|expected| expected == received),
            "only part of it arrived"
        );
        Ok(Outcome::Done(etag))
    }

    /// Moves it to the server's trash, if it is still that version.
    pub async fn delete(&self, path: &str, etag: Option<&str>) -> Result<Outcome> {
        let mut request = self.request("DELETE", path);
        if let Some(etag) = etag {
            request = request.header("if", format!("([{etag}])"));
        }
        match request.send().await?.status() {
            StatusCode::NO_CONTENT | StatusCode::NOT_FOUND => Ok(Outcome::Done(String::new())),
            StatusCode::PRECONDITION_FAILED => Ok(Outcome::Changed),
            StatusCode::LOCKED => bail!("it is open in another program on the server"),
            status => bail!("the server answered {status}"),
        }
    }
}

/// HomeCloud's etags are a file's size and time to the nanosecond. The
/// protocol's own date is only to the second, in which two different files
/// can both have been written.
fn time_in(etag: &str) -> Option<i128> {
    let (_, time) = etag.trim_matches('"').split_once('-')?;
    i128::from_str_radix(time, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_server_calls_a_file_cannot_lead_out_of_the_folder() {
        let server =
            Server::new("http://home/dav/Home/Docs", "a".into(), "b".into()).expect("server");
        assert_eq!(server.relative("/dav/Home/Docs/").expect("root"), "");
        assert_eq!(
            server
                .relative("/dav/Home/Docs/a%20b/%C3%A9.txt")
                .expect("file"),
            "a b/é.txt"
        );
        for hostile in [
            "/dav/Home/Docs/../../../etc/passwd",
            "/dav/Home/Docs/%2e%2e/x",
            "/dav/Home/Docs/..%2f..%2fx",
            "/dav/Home/Other/x",
            "http://evil/dav/Home/x",
        ] {
            assert!(server.relative(hostile).is_err(), "{hostile}");
        }
        // One name, and only a letter in it where this is not Windows.
        assert_eq!(
            server.relative("/dav/Home/Docs/a%5cb").expect("file"),
            "a\\b"
        );
        assert_eq!(
            server.at("a b/100%#?.txt").path(),
            "/dav/Home/Docs/a%20b/100%25%23%3F.txt"
        );
    }
}
