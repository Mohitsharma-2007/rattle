//! Each host's file, refused values and stable output.

use crate::{cloud_run, container_instances, ecs, fly, google_setup, kubernetes, App, DeployError};

fn notes() -> App {
    App::new("notes", "ghcr.io/openrattleorg/notes:1.0").unwrap()
}

#[test]
fn each_file_names_the_image_port_and_health_path() {
    let app = notes().port(9000).unwrap().health("/ready").unwrap();
    let files = [fly::fly_toml(&app), cloud_run::service_yaml(&app), kubernetes::manifest_yaml(&app)];
    for file in &files {
        assert!(file.contains("ghcr.io/openrattleorg/notes:1.0"), "{file}");
        assert!(file.contains("9000"), "{file}");
        assert!(file.contains("path: \"/ready\"") || file.contains("path = \"/ready\""), "{file}");
    }
    assert!(files[0].contains("internal_port = 9000\n  force_https = true"));
    assert!(files[1].contains("containerPort: 9000"));
    assert!(files[2].contains("targetPort: 9000"));
}

#[test]
fn kubernetes_runs_without_root_on_a_read_only_root() {
    let m = kubernetes::manifest_yaml(&notes());
    for line in [
        "runAsNonRoot: true",
        "runAsUser: 65534",
        "allowPrivilegeEscalation: false",
        "readOnlyRootFilesystem: true",
        "drop: [\"ALL\"]",
        "automountServiceAccountToken: false",
    ] {
        assert!(m.contains(line), "missing {line}");
    }
    assert!(kubernetes::manifest_yaml(&notes().instances(0, 2).unwrap()).contains("replicas: 1\n"));
}

#[test]
fn scaling_follows_the_instance_limits() {
    let app = notes().instances(0, 5).unwrap();
    assert!(fly::fly_toml(&app).contains("auto_stop_machines = \"stop\""));
    assert!(fly::fly_toml(&app).contains("min_machines_running = 0"));
    let run = cloud_run::service_yaml(&app);
    assert!(run.contains("minScale: \"0\"") && run.contains("maxScale: \"5\""));
    assert!(fly::fly_toml(&notes()).contains("auto_stop_machines = \"off\""));
}

#[test]
fn values_that_could_break_out_are_refused() {
    assert_eq!(App::new("Notes", "x"), Err(DeployError::BadName("Notes".into())));
    assert_eq!(App::new("notes-", "x"), Err(DeployError::BadName("notes-".into())));
    assert_eq!(App::new("1notes", "x"), Err(DeployError::BadName("1notes".into())));
    assert_eq!(App::new(&"a".repeat(64), "x"), Err(DeployError::BadName("a".repeat(64))));
    assert!(App::new(&"a".repeat(63), "x").is_ok());
    assert_eq!(App::new("notes", "x\"\n[env]"), Err(DeployError::BadImage("x\"\n[env]".into())));
    assert_eq!(App::new("notes", ""), Err(DeployError::BadImage("".into())));
    assert_eq!(notes().health("ready"), Err(DeployError::BadPath("ready".into())));
    assert_eq!(notes().health("/a b"), Err(DeployError::BadPath("/a b".into())));
    assert_eq!(notes().port(0), Err(DeployError::BadNumber("port")));
    assert_eq!(notes().instances(3, 2), Err(DeployError::BadNumber("instances")));
    assert_eq!(notes().instances(0, 0), Err(DeployError::BadNumber("instances")));
    assert_eq!(notes().memory_mb(0), Err(DeployError::BadNumber("memory")));
    assert_eq!(notes().region("us central"), Err(DeployError::BadRegion("us central".into())));
}

#[test]
fn the_same_app_gives_the_same_fly_toml() {
    assert_eq!(
        fly::fly_toml(&notes()),
        "app = \"notes\"\nprimary_region = \"iad\"\n\n[build]\n  image = \"ghcr.io/openrattleorg/notes:1.0\"\n\n[env]\n  PORT = \"8080\"\n\n\
         [http_service]\n  internal_port = 8080\n  force_https = true\n  auto_stop_machines = \"off\"\n  auto_start_machines = true\n  min_machines_running = 1\n\n\
         [http_service.concurrency]\n  type = \"requests\"\n  soft_limit = 200\n\n\
         [[http_service.checks]]\n  method = \"GET\"\n  path = \"/health\"\n  interval = \"15s\"\n  timeout = \"2s\"\n  grace_period = \"5s\"\n\n\
         [[vm]]\n  memory = \"256mb\"\n  cpus = 1\n"
    );
}

/// YAML reads a bare `true`, `no`, `null`, `12345` or `1.0` as a boolean,
/// null or number, and refuses a bare `-`, `@x` or a value ending in `:`.
/// Every name, image, path and region the checks let through must reach
/// the host as the same string, so each is written double-quoted.
#[test]
fn yaml_values_stay_strings_whatever_they_look_like() {
    let cases = [("true", "12345", "/1.0", "123"), ("no", "1.0", "/", "1"), ("null", "ghcr.io/x/y:", "/-", "0"), ("n", "@x", "/n", "no"), ("y", "-", "/y", "true")];
    for (name, image, health, region) in cases {
        let app = App::new(name, image).unwrap().health(health).unwrap().region(region).unwrap();
        let run = cloud_run::service_yaml(&app);
        let kube = kubernetes::manifest_yaml(&app);
        for file in [&run, &kube] {
            for line in file.lines() {
                let (key, value) = line.trim_start_matches([' ', '-']).split_once(": ").unwrap_or_default();
                let from_app = ["name", "app", "image", "path", "cloud.googleapis.com/location"].contains(&key);
                if from_app && value != "PORT" {
                    assert!(value.len() > 2 && value.starts_with('"') && value.ends_with('"'), "bare {line} in\n{file}");
                }
            }
            assert!(file.contains(&format!("image: \"{image}\"\n")), "{file}");
            assert!(file.contains(&format!("path: \"{health}\"\n")), "{file}");
        }
        assert!(run.contains(&format!("  name: \"{name}\"\n")), "{run}");
        assert!(run.contains(&format!("cloud.googleapis.com/location: \"{region}\"\n")), "{run}");
        assert_eq!(kube.matches(&format!(": \"{name}\"\n")).count(), 7, "{kube}");
    }
}

#[test]
fn an_ecs_template_has_the_service_and_its_two_roles() {
    let app = notes().port(9000).unwrap().health("/ready").unwrap().instances(0, 5).unwrap();
    assert_eq!(
        ecs::template_yaml(&app).unwrap(),
        "AWSTemplateFormatVersion: \"2010-09-09\"
Resources:
  ExecutionRole:
    Type: AWS::IAM::Role
    Properties:
      AssumeRolePolicyDocument:
        Version: \"2012-10-17\"
        Statement:
        - Effect: Allow
          Principal:
            Service: ecs-tasks.amazonaws.com
          Action: sts:AssumeRole
      ManagedPolicyArns:
      - !Sub \"arn:${AWS::Partition}:iam::aws:policy/service-role/AmazonECSTaskExecutionRolePolicy\"
  InfrastructureRole:
    Type: AWS::IAM::Role
    Properties:
      AssumeRolePolicyDocument:
        Version: \"2012-10-17\"
        Statement:
        - Effect: Allow
          Principal:
            Service: ecs.amazonaws.com
          Action: sts:AssumeRole
      ManagedPolicyArns:
      - !Sub \"arn:${AWS::Partition}:iam::aws:policy/service-role/AmazonECSInfrastructureRoleforExpressGatewayServices\"
  Service:
    Type: AWS::ECS::ExpressGatewayService
    Properties:
      ServiceName: \"notes\"
      ExecutionRoleArn: !GetAtt ExecutionRole.Arn
      InfrastructureRoleArn: !GetAtt InfrastructureRole.Arn
      Cpu: \"256\"
      Memory: \"512\"
      HealthCheckPath: \"/ready\"
      PrimaryContainer:
        Image: \"ghcr.io/openrattleorg/notes:1.0\"
        ContainerPort: 9000
        Environment:
        - Name: PORT
          Value: \"9000\"
      ScalingTarget:
        MinTaskCount: 1
        MaxTaskCount: 5
Outputs:
  Endpoint:
    Value: !GetAtt Service.Endpoint
"
    );
}

#[test]
fn ecs_gets_the_smallest_size_that_has_the_memory() {
    let sizes = [
        (1, 256, 512),
        (513, 256, 1024),
        (1025, 256, 2048),
        (2049, 512, 3072),
        (4097, 1024, 5120),
        (8193, 2048, 9216),
        (16385, 4096, 17408),
        (30720, 4096, 30720),
        (30721, 8192, 32768),
        (32769, 8192, 36864),
        (61440, 8192, 61440),
    ];
    for (mb, cpu, memory) in sizes {
        let yaml = ecs::template_yaml(&notes().memory_mb(mb).unwrap()).unwrap();
        assert!(yaml.contains(&format!("Cpu: \"{cpu}\"\n      Memory: \"{memory}\"\n")), "{mb}: {yaml}");
    }
    assert_eq!(ecs::template_yaml(&notes().memory_mb(61441).unwrap()), Err(DeployError::BadNumber("memory")));
}

#[test]
fn an_oracle_instance_runs_without_root_on_a_read_only_root() {
    let app = notes().port(9000).unwrap().health("/ready").unwrap().memory_mb(1025).unwrap();
    assert_eq!(
        container_instances::instance_json(&app).unwrap(),
        r#"{
  "displayName": "notes",
  "shape": "CI.Standard.E4.Flex",
  "shapeConfig": {"ocpus": 1, "memoryInGBs": 2},
  "containerRestartPolicy": "ALWAYS",
  "containers": [
    {
      "displayName": "notes",
      "imageUrl": "ghcr.io/openrattleorg/notes:1.0",
      "environmentVariables": {"PORT": "9000"},
      "healthChecks": [
        {
          "healthCheckType": "HTTP",
          "path": "/ready",
          "port": 9000,
          "initialDelayInSeconds": 5,
          "intervalInSeconds": 15,
          "failureThreshold": 3,
          "failureAction": "KILL"
        }
      ],
      "securityContext": {
        "securityContextType": "LINUX",
        "runAsUser": 65534,
        "runAsGroup": 65534,
        "isNonRootUserCheckEnabled": true,
        "isRootFileSystemReadonly": true,
        "capabilities": {"dropCapabilities": ["ALL"]}
      }
    }
  ]
}
"#
    );
}

#[test]
fn oracle_gets_no_more_than_one_instance_and_64_gb() {
    let json = |app: App| container_instances::instance_json(&app);
    assert!(json(notes()).unwrap().contains("\"memoryInGBs\": 1}"));
    assert!(json(notes().memory_mb(65536).unwrap()).unwrap().contains("\"memoryInGBs\": 64}"));
    assert_eq!(json(notes().memory_mb(65537).unwrap()), Err(DeployError::BadNumber("memory")));
    assert_eq!(json(notes().instances(2, 2).unwrap()), Err(DeployError::BadNumber("instances")));
}

/// As for the other YAML files: each value from the app is double-quoted.
#[test]
fn ecs_and_oracle_values_stay_strings_whatever_they_look_like() {
    for (name, image, health) in [("true", "12345", "/1.0"), ("no", "1.0", "/"), ("null", "x:", "/-"), ("y", "-", "/y")] {
        let app = App::new(name, image).unwrap().health(health).unwrap();
        let yaml = ecs::template_yaml(&app).unwrap();
        for line in [format!("ServiceName: \"{name}\"\n"), format!("Image: \"{image}\"\n"), format!("HealthCheckPath: \"{health}\"\n")] {
            assert!(yaml.contains(&line), "{line} in\n{yaml}");
        }
        let json = container_instances::instance_json(&app).unwrap();
        for part in [format!("\"displayName\": \"{name}\","), format!("\"imageUrl\": \"{image}\","), format!("\"path\": \"{health}\",")] {
            assert!(json.contains(&part), "{part} in\n{json}");
        }
    }
}

#[test]
fn a_google_setup_keeps_the_database_and_the_bucket_private() {
    let tf = google_setup::main_tf(&notes()).unwrap();
    for line in [
        "ipv4_enabled    = false",
        "ssl_mode        = \"ENCRYPTED_ONLY\"",
        "server_ca_mode  = \"GOOGLE_MANAGED_CAS_CA\"",
        "public_access_prevention    = \"enforced\"",
        "uniform_bucket_level_access = true",
    ] {
        assert!(tf.contains(line), "missing {line}");
    }
}

#[test]
fn a_google_setup_keeps_its_data_when_it_is_taken_down() {
    let tf = google_setup::main_tf(&notes()).unwrap();
    for line in ["  deletion_protection = true\n", "deletion_protection_enabled = true", "force_destroy               = false", "deletion_policy = \"ABANDON\""] {
        assert!(tf.contains(line), "missing {line}");
    }
}

/// The server signs in as its account. A password or a key would also stay in
/// the tool's state file.
#[test]
fn a_google_setup_has_no_secret() {
    let tf = google_setup::main_tf(&notes()).unwrap();
    assert!(tf.contains("type           = \"CLOUD_IAM_SERVICE_ACCOUNT\""));
    for line in tf.lines().filter(|line| !line.trim_start().starts_with('#')) {
        for word in ["password", "secret", "service_account_key", "sensitive"] {
            assert!(!line.contains(word), "{line}");
        }
    }
}

#[test]
fn a_google_setup_runs_the_app_as_it_was_described() {
    let app = notes().port(9000).unwrap().health("/ready").unwrap().instances(0, 5).unwrap().memory_mb(512).unwrap();
    let tf = google_setup::main_tf(&app).unwrap();
    for line in [
        "image = \"ghcr.io/openrattleorg/notes:1.0\"\n",
        "container_port = 9000\n",
        "min_instance_count = 0\n",
        "max_instance_count = 5\n",
        "memory = \"512Mi\"\n",
        "account_id   = \"notes-server\"\n",
        "name                        = \"${var.project}-notes-files\"\n",
    ] {
        assert!(tf.contains(line), "missing {line}");
    }
    assert_eq!(tf.matches("path = \"/ready\"\n").count(), 2);
}

/// An image may hold an `@`, so it can look like a mark of the template.
#[test]
fn a_value_that_looks_like_a_mark_stays_as_it_is() {
    let app = App::new("notes", "x@NAME@y@PORT@z").unwrap();
    let tf = google_setup::main_tf(&app).unwrap();
    assert!(tf.contains("image = \"x@NAME@y@PORT@z\"\n"));
    assert!(!tf.replace("x@NAME@y@PORT@z", "").contains('@'));
}

#[test]
fn google_gets_only_names_and_memory_that_fit() {
    let named = |n: usize| google_setup::main_tf(&App::new(&"a".repeat(n), "x").unwrap());
    assert!(named(23).is_ok());
    assert_eq!(named(24), Err(DeployError::BadName("a".repeat(24))));
    let with = |mb: u32| google_setup::main_tf(&notes().memory_mb(mb).unwrap());
    assert!(with(1).unwrap().contains("memory = \"128Mi\""));
    assert!(with(4096).unwrap().contains("memory = \"4096Mi\""));
    assert_eq!(with(4097), Err(DeployError::BadNumber("memory")));
}
