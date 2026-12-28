//! One arm per wire command. Rows are turned into paths here, as the request arrives: what a listing
//! does later can never point a queued change at another file.
use super::server::Server;
use crate::jsondoc::Json;

mod files;
mod info;
mod jobs;
mod rows;
mod search;

impl Server {
    pub(super) fn request(&mut self, command: &str, doc: &Json) {
        match command {
            "list" => self.list(doc),
            "window" | "sort" | "outline" | "listpaths" | "filter" | "locate" | "paths"
            | "peek" => self.rows_request(command, doc),
            "search" | "searchopen" | "searchquery" | "searchcancel" | "searchclose"
            | "searchremap" => self.search_request(command, doc),
            "thumb" | "thumbcancel" | "trashthumb" => self.thumb_request(command, doc),
            "mkdir" | "newfile" | "rename" | "bulkrename" | "duplicate" | "link" | "pasteimage"
            | "trash" | "delete" | "undo" | "redo" | "emptytrash" | "trashbrowse"
            | "menuaction" => self.file_request(command, doc),
            "transfer" | "transfercancel" | "jobs" | "archive" | "collisions"
            | "mergecollisions" => self.job_request(command, doc),
            _ => self.info_request(command, doc),
        }
    }
}
