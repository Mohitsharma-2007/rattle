//! Amazon ECS: a CloudFormation template with an Express service, for `aws
//! cloudformation deploy`.
//!
//! Owns: the template. ECS makes the load balancer with its HTTPS address,
//! the security groups and the scaling from it, and runs the image's own
//! user. The region is a flag of the command, so it isn't written here.

use crate::{App, DeployError};

/// Fargate's sizes: CPU units, the most memory in MB that goes with them, and
/// the step from one memory size to the next. The first has two steps.
const SIZES: [(u32, u32, u32); 7] = [
    (256, 1024, 512),
    (256, 2048, 1024),
    (512, 4096, 1024),
    (1024, 8192, 1024),
    (2048, 16384, 1024),
    (4096, 30720, 1024),
    (8192, 61440, 4096),
];

/// The smallest of Fargate's sizes that has `mb` of memory, as CPU units and
/// MB, or `None` when there is none.
fn size(mb: u32) -> Option<(u32, u32)> {
    let (cpu, _, step) = *SIZES.iter().find(|(_, most, _)| mb <= *most)?;
    Some((cpu, mb.next_multiple_of(step)))
}

/// The template for `app`: the image, its port and `PORT`, the health path,
/// the task limits (at least one, as nothing would start a stopped app), the
/// smallest size that has the memory, and the two roles that ECS needs, each
/// with only the policy that AWS keeps for it. Refused when the app asks for
/// more than 60 GB.
pub fn template_yaml(app: &App) -> Result<String, DeployError> {
    let (cpu, memory) = size(app.memory_mb).ok_or(DeployError::BadNumber("memory"))?;
    let role = |name: &str, service: &str, policy: &str| {
        format!(
            "  {name}:\n    Type: AWS::IAM::Role\n    Properties:\n      AssumeRolePolicyDocument:\n        Version: \"2012-10-17\"\n\
             \x20       Statement:\n        - Effect: Allow\n          Principal:\n            Service: {service}.amazonaws.com\n          Action: sts:AssumeRole\n\
             \x20     ManagedPolicyArns:\n      - !Sub \"arn:${{AWS::Partition}}:iam::aws:policy/service-role/{policy}\"\n"
        )
    };
    Ok(format!(
        "AWSTemplateFormatVersion: \"2010-09-09\"\nResources:\n{execution}{infrastructure}\
         \x20 Service:\n    Type: AWS::ECS::ExpressGatewayService\n    Properties:\n      ServiceName: \"{name}\"\n\
         \x20     ExecutionRoleArn: !GetAtt ExecutionRole.Arn\n      InfrastructureRoleArn: !GetAtt InfrastructureRole.Arn\n\
         \x20     Cpu: \"{cpu}\"\n      Memory: \"{memory}\"\n      HealthCheckPath: \"{health}\"\n\
         \x20     PrimaryContainer:\n        Image: \"{image}\"\n        ContainerPort: {port}\n\
         \x20       Environment:\n        - Name: PORT\n          Value: \"{port}\"\n\
         \x20     ScalingTarget:\n        MinTaskCount: {min}\n        MaxTaskCount: {max}\n\
         Outputs:\n  Endpoint:\n    Value: !GetAtt Service.Endpoint\n",
        execution = role("ExecutionRole", "ecs-tasks", "AmazonECSTaskExecutionRolePolicy"),
        infrastructure = role("InfrastructureRole", "ecs", "AmazonECSInfrastructureRoleforExpressGatewayServices"),
        name = app.name,
        health = app.health,
        image = app.image,
        port = app.port,
        min = app.min.max(1),
        max = app.max,
    ))
}
