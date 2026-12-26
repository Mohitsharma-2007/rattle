//! A whole setup on Google Cloud, for OpenTofu or Terraform: the app on Cloud
//! Run with its own PostgreSQL database, bucket, network and account.
//!
//! Owns: the template. It holds no secret and asks for none: the server signs
//! in to the database and the bucket as its own service account. The project,
//! the region and the size of the database are variables of the tool, so
//! they aren't written here.

use crate::{App, DeployError};

/// The longest name that still fits, with its ending, in what Google allows
/// for a service account (30 characters) and a bucket (63, the project's own
/// name included).
const LONGEST_NAME: usize = 23;

/// The most memory that Cloud Run gives to one processor, in MB.
const MOST_MEMORY: u32 = 4096;

/// The least that Cloud Run gives.
const LEAST_MEMORY: u32 = 128;

/// The `main.tf` for `app`. The database has no public address, takes only
/// TLS and is reached over the app's own network; the bucket can't be made
/// public. Neither is deleted with the setup while it holds data. Refused when
/// the name is longer than 23 characters or the app asks for more than 4 GB.
pub fn main_tf(app: &App) -> Result<String, DeployError> {
    if app.name.len() > LONGEST_NAME {
        return Err(DeployError::BadName(app.name.clone()));
    }
    if app.memory_mb > MOST_MEMORY {
        return Err(DeployError::BadNumber("memory"));
    }
    let port = app.port.to_string();
    let memory = app.memory_mb.max(LEAST_MEMORY).to_string();
    let (min, max) = (app.min.to_string(), app.max.to_string());
    let values = [
        ("@NAME@", &app.name),
        ("@IMAGE@", &app.image),
        ("@PORT@", &port),
        ("@HEALTH@", &app.health),
        ("@MEMORY@", &memory),
        ("@MIN@", &min),
        ("@MAX@", &max),
    ];
    // Piece by piece, so that a value is never searched for another mark: an
    // image may hold an `@`.
    let mut text = String::new();
    let mut rest = TEMPLATE;
    while let Some((at, mark, value)) = values.iter().filter_map(|(mark, value)| Some((rest.find(mark)?, mark, value))).min() {
        text.push_str(&rest[..at]);
        text.push_str(value);
        rest = &rest[at + mark.len()..];
    }
    text.push_str(rest);
    Ok(text)
}

const TEMPLATE: &str = r#"terraform {
  required_version = ">= 1.6"
  required_providers {
    google = {
      source  = "hashicorp/google"
      version = "~> 7.0"
    }
  }
}

variable "project" {
  description = "The ID of the Google Cloud project"
  type        = string
}

variable "region" {
  description = "Where everything runs, such as europe-west4"
  type        = string
}

variable "database_tier" {
  description = "The size of the database's machine"
  type        = string
  default     = "db-custom-1-3840"
}

provider "google" {
  project = var.project
  region  = var.region
}

resource "google_project_service" "needed" {
  for_each = toset([
    "compute.googleapis.com",
    "iam.googleapis.com",
    "run.googleapis.com",
    "servicenetworking.googleapis.com",
    "sqladmin.googleapis.com",
    "storage.googleapis.com",
  ])
  service            = each.value
  disable_on_destroy = false
}

# The account that the server runs as. It has no key.
resource "google_service_account" "server" {
  account_id   = "@NAME@-server"
  display_name = "@NAME@-server"
  depends_on   = [google_project_service.needed]
}

# The network between the server and the database.
resource "google_compute_network" "main" {
  name                    = "@NAME@"
  auto_create_subnetworks = false
  depends_on              = [google_project_service.needed]
}

resource "google_compute_subnetwork" "server" {
  name                     = "@NAME@-server"
  network                  = google_compute_network.main.id
  region                   = var.region
  ip_cidr_range            = "10.0.0.0/24"
  private_ip_google_access = true
}

resource "google_compute_global_address" "database" {
  name          = "@NAME@-database"
  network       = google_compute_network.main.id
  purpose       = "VPC_PEERING"
  address_type  = "INTERNAL"
  prefix_length = 20
}

resource "google_service_networking_connection" "database" {
  network                 = google_compute_network.main.id
  service                 = "servicenetworking.googleapis.com"
  reserved_peering_ranges = [google_compute_global_address.database.name]
}

resource "google_sql_database_instance" "main" {
  name                = "@NAME@"
  region              = var.region
  database_version    = "POSTGRES_17"
  deletion_protection = true
  depends_on          = [google_service_networking_connection.database]

  settings {
    edition                     = "ENTERPRISE"
    tier                        = var.database_tier
    deletion_protection_enabled = true

    ip_configuration {
      ipv4_enabled    = false
      private_network = google_compute_network.main.id
      ssl_mode        = "ENCRYPTED_ONLY"
      server_ca_mode  = "GOOGLE_MANAGED_CAS_CA"
    }

    backup_configuration {
      enabled                        = true
      point_in_time_recovery_enabled = true
    }

    database_flags {
      name  = "cloudsql.iam_authentication"
      value = "on"
    }
  }
}

resource "google_sql_database" "main" {
  name            = "app"
  instance        = google_sql_database_instance.main.name
  deletion_policy = "ABANDON"
}

# The server signs in with a token of its account, so there is no password.
resource "google_sql_user" "server" {
  name           = trimsuffix(google_service_account.server.email, ".gserviceaccount.com")
  type           = "CLOUD_IAM_SERVICE_ACCOUNT"
  instance       = google_sql_database_instance.main.name
  database_roles = ["cloudsqlsuperuser"]
}

resource "google_project_iam_member" "database" {
  project = var.project
  role    = "roles/cloudsql.instanceUser"
  member  = google_service_account.server.member
}

data "google_sql_ca_certs" "main" {
  instance = google_sql_database_instance.main.name
}

resource "google_storage_bucket" "files" {
  name                        = "${var.project}-@NAME@-files"
  location                    = var.region
  uniform_bucket_level_access = true
  public_access_prevention    = "enforced"
  force_destroy               = false
  depends_on                  = [google_project_service.needed]
}

resource "google_storage_bucket_iam_member" "server" {
  bucket = google_storage_bucket.files.name
  role   = "roles/storage.objectUser"
  member = google_service_account.server.member
}

resource "google_cloud_run_v2_service" "server" {
  name                = "@NAME@"
  location            = var.region
  deletion_protection = false
  depends_on = [
    google_project_iam_member.database,
    google_sql_database.main,
    google_storage_bucket_iam_member.server,
  ]

  template {
    service_account = google_service_account.server.email

    scaling {
      min_instance_count = @MIN@
      max_instance_count = @MAX@
    }

    vpc_access {
      egress = "PRIVATE_RANGES_ONLY"
      network_interfaces {
        network    = google_compute_network.main.id
        subnetwork = google_compute_subnetwork.server.id
      }
    }

    containers {
      image = "@IMAGE@"

      ports {
        container_port = @PORT@
      }

      resources {
        limits = {
          cpu    = "1"
          memory = "@MEMORY@Mi"
        }
      }

      startup_probe {
        period_seconds    = 2
        failure_threshold = 15
        http_get {
          path = "@HEALTH@"
        }
      }

      liveness_probe {
        period_seconds = 15
        http_get {
          path = "@HEALTH@"
        }
      }

      env {
        name  = "DATABASE_HOST"
        value = google_sql_database_instance.main.private_ip_address
      }
      # The name in the database's certificate. The host above is an address.
      env {
        name = "DATABASE_SERVER_NAME"
        value = trimsuffix(one([
          for name in google_sql_database_instance.main.dns_names : name.name
          if name.connection_type == "PRIVATE_SERVICES_ACCESS" && name.dns_scope == "INSTANCE"
        ]), ".")
      }
      # The certificates that the database's own leads to, as PEM. They are public.
      env {
        name  = "DATABASE_ROOTS"
        value = join("\n", data.google_sql_ca_certs.main.certs[*].cert)
      }
      env {
        name  = "DATABASE_NAME"
        value = google_sql_database.main.name
      }
      env {
        name  = "DATABASE_USER"
        value = google_sql_user.server.name
      }
      env {
        name  = "BUCKET"
        value = google_storage_bucket.files.name
      }
    }
  }
}

# Everybody may open the site. Without this only accounts of the project can.
resource "google_cloud_run_v2_service_iam_member" "public" {
  name     = google_cloud_run_v2_service.server.name
  location = var.region
  role     = "roles/run.invoker"
  member   = "allUsers"
}

output "address" {
  value = google_cloud_run_v2_service.server.uri
}
"#;
